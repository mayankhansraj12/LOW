//! The host server end to end (layer 3 of the app plan's tests): the real server on a
//! `tokio::io::duplex`, a scripted model, and a client that applies the updates the way
//! the protocol says. Two sessions at once, attach and paging, how often updates go out,
//! a stalled client, an approval, a locked session, a hidden window, shutdown.

mod common;

use common::{Client, Home, Mirror, PATIENCE};
use low_bridge::MockScript;
use low_bridge::mock::{MockModel, MockReading, MockReply};
use low_bridge::wire::{CellKind, DiffKind, PendingView, Phase};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::Instant;

fn echo() -> MockReply {
    MockReply {
        echo: true,
        repeat: true,
        ..Default::default()
    }
}

/// The most notifications that arrived within any one second.
fn per_second(times: &[Instant]) -> usize {
    let mut best = 0;
    for (i, t) in times.iter().enumerate() {
        let n = times[i..]
            .iter()
            .take_while(|u| u.duration_since(*t) < Duration::from_secs(1))
            .count();
        best = best.max(n);
    }
    best
}

fn done(m: &Mirror, cells: usize) -> bool {
    !m.state.status.busy
        && m.state.cells.len() == cells
        && m.state.cells.iter().all(|c| !c.streaming)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_sessions_stream_at_once_and_keep_separate_transcripts() {
    let home = Home::new("two");
    let reply = MockReply {
        chunk: Some(3),
        delay_ms: 5,
        ..echo()
    };
    let mut c = Client::start(&home, MockScript::replies([reply]));
    c.hello().await;
    let (pa, a) = c.new_session(&home.folder("alpha")).await;
    let (pb, b) = c.new_session(&home.folder("beta")).await;
    assert_ne!(pa, pb);
    assert_ne!(a, b);
    let mut ma = c.attach(&a, 200).await;
    let mut mb = c.attach(&b, 200).await;
    // Both turns run at the same time.
    c.ok("session.send", json!({"id": a, "text": "hello from alpha"}))
        .await;
    c.ok("session.send", json!({"id": b, "text": "hello from beta"}))
        .await;
    c.follow(&mut ma, |m| done(m, 2)).await;
    c.follow(&mut mb, |m| done(m, 2)).await;
    for (m, who) in [(&ma, "alpha"), (&mb, "beta")] {
        assert_eq!(m.kinds(), [CellKind::User, CellKind::Assistant]);
        assert_eq!(m.state.cells[0].text, format!("hello from {who}"));
        assert_eq!(m.plain(1), format!("hello from {who}"));
        assert_eq!(m.state.status.phase, Phase::Idle);
        assert!(m.state.status.last_turn.is_some());
    }
    // Each session's updates are numbered on their own.
    assert!(ma.updates >= 2 && mb.updates >= 2);
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attach_returns_the_last_cells_and_older_ones_page_in() {
    let home = Home::new("paging");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let mut m = c.attach(&id, 200).await;
    for n in 1..=4 {
        c.ok(
            "session.send",
            json!({"id": id, "text": format!("message {n}")}),
        )
        .await;
        c.follow(&mut m, |m| done(m, 2 * n)).await;
    }
    c.ok("session.detach", json!({"id": id})).await;

    // Attaching again starts over: the last 3 of 8 cells, versions from 1 by index.
    let state = c.ok("session.attach", json!({"id": id, "window": 3})).await;
    assert_eq!(state["seq"], 0);
    assert_eq!(state["total_cells"], 8);
    let held: Vec<(u64, u64)> = state["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["index"].as_u64().unwrap(), c["version"].as_u64().unwrap()))
        .collect();
    assert_eq!(held, [(5, 6), (6, 7), (7, 8)]);
    // Replayed user cells carry their transcript item, so the app can rewind to them.
    assert!(state["cells"][1]["item"].is_u64(), "{}", state["cells"][1]);

    let page = c
        .ok("session.cells", json!({"id": id, "before": 5, "limit": 3}))
        .await;
    let idx = |v: &Value| -> Vec<u64> {
        v["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["index"].as_u64().unwrap())
            .collect()
    };
    assert_eq!(idx(&page), [2, 3, 4]);
    let page = c
        .ok("session.cells", json!({"id": id, "before": 2, "limit": 3}))
        .await;
    assert_eq!(idx(&page), [0, 1], "fewer than the limit: the start");
    assert_eq!(page["cells"][0]["text"], "message 1");

    let text = c
        .ok("session.cell_text", json!({"id": id, "index": 7}))
        .await;
    assert_eq!(text["text"], "message 4");
    let (kind, _) = c
        .fails("session.cell_text", json!({"id": id, "index": 99}))
        .await;
    assert_eq!(kind, "bad_params");
    for limit in [0, 501] {
        let (kind, msg) = c
            .fails(
                "session.cells",
                json!({"id": id, "before": 5, "limit": limit}),
            )
            .await;
        assert_eq!(kind, "bad_params");
        assert_eq!(msg, "session.cells: limit must be 1 to 500");
    }

    c.ok("session.detach", json!({"id": id})).await;
    c.ok("session.detach", json!({"id": id})).await; // not an error
    let (kind, msg) = c
        .fails("session.cells", json!({"id": id, "before": 5, "limit": 3}))
        .await;
    assert_eq!(
        (kind.as_str(), msg),
        ("not_attached", format!("session {id} is not attached"))
    );
    let (kind, _) = c
        .fails(
            "session.attach",
            json!({"id": "20250101-0000-zzzzzz", "window": 5}),
        )
        .await;
    assert_eq!(kind, "unknown_session");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_thousand_deltas_arrive_as_at_most_thirty_updates_a_second() {
    let home = Home::new("coalesce");
    let pieces: Vec<String> = (0..2000).map(|i| format!("w{i} ")).collect();
    let full = pieces.concat();
    let reply = MockReply {
        text: pieces,
        delay_ms: 1,
        ..Default::default()
    };
    let mut c = Client::start(&home, MockScript::replies([reply]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let mut m = c.attach(&id, 200).await;
    let started = Instant::now();
    c.ok("session.send", json!({"id": id, "text": "go"})).await;
    c.follow(&mut m, |m| done(m, 2)).await;
    let took = started.elapsed();
    let times: Vec<Instant> = c
        .log
        .iter()
        .filter(|g| g.method() == Some("session.update"))
        .map(|g| g.at)
        .collect();
    let most = per_second(&times);
    eprintln!(
        "2000 deltas over {took:?}: {} updates, at most {most} in one second",
        times.len()
    );
    assert!(most <= 31, "{most} updates in one second");
    // And no more than that over the whole stream, however long it took: the mock's 1 ms
    // pause is a few seconds of deltas on a Mac, and twenty on Windows, whose timer ticks
    // every 15.6 ms.
    let span = match (times.first(), times.last()) {
        (Some(a), Some(b)) => (*b - *a).as_secs_f64(),
        _ => 0.0,
    };
    assert!(
        times.len() as f64 <= 31.0 * span + 3.0,
        "{} updates for 2000 deltas over {span:.1} s",
        times.len()
    );
    // Nothing was lost on the way: the markdown source and the blocks are the host's.
    let text = c
        .ok("session.cell_text", json!({"id": id, "index": 1}))
        .await;
    assert_eq!(text["text"], full.as_str());
    assert_eq!(m.cell(1).unwrap().text_len as usize, full.len());
    let fresh = c.attach(&id, 200).await;
    let strip = |m: &Mirror| -> Vec<Value> {
        m.state
            .cells
            .iter()
            .map(|c| {
                let mut v = serde_json::to_value(c).unwrap();
                v.as_object_mut().unwrap().remove("version");
                v.as_object_mut().unwrap().remove("elapsed_ms");
                v
            })
            .collect()
    };
    assert_eq!(strip(&m), strip(&fresh));
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_progress_goes_out_at_most_four_times_a_second() {
    let home = Home::new("reading");
    let reply = MockReply {
        reading: Some(MockReading {
            total: 1200,
            cached: 0,
            steps: (1..=60).map(|i| i * 20).collect(),
        }),
        delay_ms: 25,
        ..MockReply::text("read it all")
    };
    let mut c = Client::start(&home, MockScript::replies([reply]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let mut m = c.attach(&id, 200).await;
    c.ok("session.send", json!({"id": id, "text": "go"})).await;
    c.follow(&mut m, |m| done(m, 2)).await;
    let reading: Vec<Instant> = c
        .log
        .iter()
        .filter(|g| {
            g.method() == Some("session.update") && g.msg["params"]["status"]["reading"].is_object()
        })
        .map(|g| g.at)
        .collect();
    let most = per_second(&reading);
    eprintln!(
        "60 reading events over 1.5 s: {} updates, at most {most} in one second",
        reading.len()
    );
    assert!(reading.len() >= 3, "progress shows: {}", reading.len());
    assert!(most <= 5, "{most} reading updates in one second");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stalled_client_gets_the_latest_state_once_not_a_backlog() {
    let home = Home::new("stall");
    let pieces: Vec<String> = (0..2000).map(|i| format!("w{i} ")).collect();
    let full = pieces.concat();
    let reply = MockReply {
        text: pieces,
        delay_ms: 1,
        ..Default::default()
    };
    // A small pipe, so the host's writer blocks soon after the client stops reading.
    let mut c = Client::start_with(&home.paths, MockScript::replies([reply]), 4096);
    c.hello().await;
    let proj = home.folder("proj");
    let (_, id) = c.new_session(&proj).await;
    let mut m = c.attach(&id, 200).await;
    // What came before the stall (the hello's command list, the attach state) is not
    // counted: only lines the client took after it stopped reading.
    let stalled = Instant::now();
    let replay = m.clone();
    c.reading(false);
    let send = c
        .send("session.send", json!({"id": id, "text": "go"}))
        .await;
    // Stalled until the whole turn is over (the session log says so).
    let log = home
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(&proj))
        .join(format!("{id}.jsonl"));
    let deadline = Instant::now() + Duration::from_secs(60);
    while !std::fs::read_to_string(&log).is_ok_and(|t| t.contains(r#"{"t":"turn""#)) {
        assert!(Instant::now() < deadline, "the turn never ended");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    c.reading(true);
    c.reply(send).await.unwrap();
    c.follow(&mut m, |m| done(m, 2)).await;
    let updates: Vec<&common::Got> = c
        .log
        .iter()
        .filter(|g| g.method() == Some("session.update"))
        .collect();
    // Before the pipe filled, a few early (small) updates got through; after that the
    // host kept one update in flight and folded everything else into the next one: the
    // first update that brings the whole text. Found by replaying the updates, so a
    // status update the host sends after it (on a slow machine) does not move it.
    let mut replay = replay;
    let whole = updates
        .iter()
        .find(|g| {
            replay.apply(&serde_json::from_value(g.msg["params"].clone()).unwrap());
            replay
                .cell(1)
                .is_some_and(|c| c.text_len as usize == full.len())
        })
        .expect("an update brings the whole text");
    let before: usize = c
        .log
        .iter()
        .take_while(|g| g.at < whole.at)
        .filter(|g| g.at >= stalled)
        .map(|g| g.msg.to_string().len() + 1)
        .sum();
    eprintln!(
        "a client stalled for the whole stream received {} updates: {before} bytes the pipe held, then the end state",
        updates.len()
    );
    assert!(
        before <= 4096 + 8192 + 1024,
        "{before} bytes before the whole text: more than the pipe holds, a backlog built up"
    );
    assert!(updates.len() < 20, "{} updates", updates.len());
    assert_eq!(m.cell(1).unwrap().text_len as usize, full.len());
    let text = c
        .ok("session.cell_text", json!({"id": id, "index": 1}))
        .await;
    assert_eq!(text["text"], full.as_str());
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edit_waits_for_approval_and_the_answer_goes_through() {
    let home = Home::new("approve");
    let proj = home.folder("proj");
    std::fs::write(proj.join("notes.txt"), "one\ntwo\nthree\n").unwrap();
    let script = MockScript::replies([
        MockReply::tool("read", json!({"path": "notes.txt"})),
        MockReply::tool(
            "edit",
            json!({"path": "notes.txt", "old": "two", "new": "2"}),
        ),
        MockReply::text("Changed `two` to `2`."),
    ]);
    let mut c = Client::start(&home, script);
    c.hello().await;
    let (_, id) = c.new_session(&proj).await;
    let mut m = c.attach(&id, 200).await;
    c.ok("session.send", json!({"id": id, "text": "fix notes.txt"}))
        .await;
    c.follow(&mut m, |m| !m.state.pending.is_empty()).await;
    let PendingView::Approval {
        id: request,
        title,
        kind,
        preview,
        ..
    } = &m.state.pending[0]
    else {
        panic!("not an approval: {:?}", m.state.pending);
    };
    assert_eq!(title, "edit notes.txt");
    assert_eq!(*kind, low_types::ToolKind::Edit);
    assert_eq!(m.state.status.phase, Phase::Waiting);
    let del = preview
        .iter()
        .find(|l| l.k == DiffKind::Del)
        .expect("a deletion");
    assert_eq!((del.t.as_str(), del.o, del.n), ("two", Some(2), None));
    let add = preview
        .iter()
        .find(|l| l.k == DiffKind::Add)
        .expect("an addition");
    assert_eq!((add.t.as_str(), add.o, add.n), ("2", None, Some(2)));
    assert!(preview.iter().any(|l| l.k == DiffKind::Hunk));
    let ctx = preview
        .iter()
        .find(|l| l.k == DiffKind::Ctx)
        .expect("context");
    assert!(ctx.o.is_some() && ctx.n.is_some());
    let request = request.0;

    c.ok(
        "session.op",
        json!({"id": id, "op": {"type": "approval", "data": {"request": request, "decision": {"type": "allow_once"}}}}),
    )
    .await;
    c.follow(&mut m, |m| done(m, 4)).await;
    assert!(m.state.pending.is_empty());
    assert_eq!(
        m.kinds(),
        [
            CellKind::User,
            CellKind::Tool,
            CellKind::Tool,
            CellKind::Assistant
        ]
    );
    let edit = m.cell(2).unwrap();
    assert_eq!(edit.title, "edit notes.txt");
    assert!(edit.summary.as_ref().unwrap().ok);
    assert_eq!(
        std::fs::read_to_string(proj.join("notes.txt")).unwrap(),
        "one\n2\nthree\n"
    );
    assert_eq!(m.state.changes.len(), 1);
    assert_eq!(m.state.changes[0].path, "notes.txt");
    assert_eq!(
        (m.state.changes[0].added, m.state.changes[0].removed),
        (1, 1)
    );
    // `suspend` and `shutdown` are not for the app to send.
    let (kind, _) = c
        .fails("session.op", json!({"id": id, "op": {"type": "shutdown"}}))
        .await;
    assert_eq!(kind, "bad_params");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_is_answered_and_leaves_pending() {
    let home = Home::new("ask");
    let script = MockScript::replies([
        MockReply::tool(
            "ask",
            json!({"question": "All tests or some?", "options": ["All", "Some"]}),
        ),
        MockReply::text("ok"),
    ]);
    let mut c = Client::start(&home, script);
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let mut m = c.attach(&id, 200).await;
    c.ok("session.send", json!({"id": id, "text": "test it"}))
        .await;
    c.follow(&mut m, |m| !m.state.pending.is_empty()).await;
    let PendingView::Ask {
        id: q,
        question,
        options,
    } = &m.state.pending[0]
    else {
        panic!("{:?}", m.state.pending);
    };
    assert_eq!(question, "All tests or some?");
    assert_eq!(options, &["All", "Some"]);
    let q = q.0;
    c.ok(
        "session.op",
        json!({"id": id, "op": {"type": "ask_answer", "data": {"request": q, "answer": "All"}}}),
    )
    .await;
    c.follow(&mut m, |m| done(m, 3)).await;
    assert!(m.state.pending.is_empty());
    c.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_open_in_another_process_is_refused_as_locked() {
    let home = Home::new("locked");
    let proj = home.folder("proj");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (project, id) = c.new_session(&proj).await;
    let mut m = c.attach(&id, 10).await;
    c.ok("session.send", json!({"id": id, "text": "hi"})).await;
    c.follow(&mut m, |m| done(m, 2)).await;
    c.ok("session.close", json!({"id": id})).await;
    c.ok("session.close", json!({"id": id})).await; // not an error
    tokio::time::sleep(Duration::from_millis(100)).await;
    let log = home
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(&proj))
        .join(format!("{id}.lock"));
    std::fs::write(&log, r#"{"pid":1,"owner":"terminal"}"#).unwrap();
    let err = c
        .call(
            "session.open",
            json!({"resume": {"project": project, "id": id}}),
        )
        .await
        .unwrap_err();
    assert_eq!(err["kind"], "locked");
    assert_eq!(
        err["message"],
        "this session is open in another LOW process (terminal, pid 1); close it there first"
    );
    // "Open elsewhere": the process, for the app's own words.
    assert_eq!(err["data"], json!({"pid": 1, "app": "terminal"}));
    // Once the other process is gone, it opens.
    std::fs::remove_file(&log).unwrap();
    c.ok(
        "session.open",
        json!({"resume": {"project": project, "id": id}}),
    )
    .await;
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hidden_window_gets_no_updates_then_one_catch_up() {
    let home = Home::new("hidden");
    let reply = MockReply {
        chunk: Some(2),
        delay_ms: 20,
        ..MockReply::text("streaming while nobody looks")
    };
    let mut c = Client::start(&home, MockScript::replies([reply]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let mut m = c.attach(&id, 200).await;
    c.ok("ui.visible", json!({"visible": false})).await;
    c.ok("session.send", json!({"id": id, "text": "go"})).await;
    // The sidebar still hears about the turn.
    let finished = c
        .wait_for(PATIENCE, |g| {
            g.method() == Some("app.event") && g.msg["params"]["data"]["status"] == "finished"
        })
        .await;
    assert!(finished.is_some(), "status events keep coming while hidden");
    let quiet = c.drain(Duration::from_millis(300)).await;
    assert!(
        quiet.iter().all(|g| g.method() != Some("session.update")),
        "no update while hidden: {quiet:?}"
    );
    c.queue.extend(quiet);
    c.ok("ui.visible", json!({"visible": true})).await;
    c.follow(&mut m, |m| done(m, 2)).await;
    assert_eq!(m.updates, 1, "one catch-up update");
    assert_eq!(m.plain(1), "streaming while nobody looks");
    let more = c.drain(Duration::from_millis(200)).await;
    assert!(more.iter().all(|g| g.method() != Some("session.update")));
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_cancels_what_is_still_running_before_it_answers() {
    let home = Home::new("cancel");
    let proj = home.folder("proj");
    let script = MockScript {
        models: vec![MockModel {
            model: "local/slow-27b".into(),
            open_delay_ms: 60_000,
            ..Default::default()
        }],
        replies: vec![echo()],
    };
    let mut c = Client::start(&home, script);
    c.hello().await;
    let p = c
        .ok("projects.add", json!({"path": proj.to_str().unwrap()}))
        .await;
    let open = c
        .send(
            "session.open",
            json!({"new": {"project": p["id"], "model": "local/slow-27b"}}),
        )
        .await;
    let list = c.ok("projects.list", json!({})).await;
    assert_eq!(list["projects"].as_array().unwrap().len(), 1);
    let shutdown = c.send("shutdown", json!({})).await;
    let r = c.reply(open).await.unwrap_err();
    assert_eq!(r["kind"], "cancelled");
    assert_eq!(r["code"], -32000);
    assert_eq!(c.reply(shutdown).await.unwrap(), json!({}));
    // The host stops after answering.
    tokio::time::timeout(PATIENCE, c.server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sidebar_events_come_before_the_reply_and_seen_clears_finished() {
    let home = Home::new("events");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    // The app says hello again after it reconnects.
    let first = c.hello().await;
    assert_eq!(c.hello().await, first);
    let proj = home.folder("proj");
    let added = c
        .send("projects.add", json!({"path": proj.to_str().unwrap()}))
        .await;
    let p = c.reply(added).await.unwrap();
    let methods: Vec<String> = c
        .log
        .iter()
        .map(|g| g.method().unwrap_or("reply").to_string())
        .collect();
    assert_eq!(
        methods[methods.len() - 2..],
        ["app.event", "reply"],
        "{methods:?}"
    );
    let project = p["id"].as_str().unwrap();
    let opened = c
        .ok(
            "session.open",
            json!({"new": {"project": project, "model": null}}),
        )
        .await;
    let id = opened["id"].as_str().unwrap().to_string();
    assert_eq!(opened["model"], "mock/demo");
    let ev = c
        .wait_for(Duration::ZERO, |g| {
            g.msg["params"]["type"] == "session_opened"
        })
        .await
        .expect("session_opened before the reply");
    assert_eq!(ev.msg["params"]["data"]["id"], id.as_str());

    // A turn in a session nobody watches: its status still reaches the sidebar.
    c.ok("session.send", json!({"id": id, "text": "hi"})).await;
    c.wait_for(PATIENCE, |g| {
        g.msg["params"]["data"]["status"] == "finished"
    })
    .await
    .expect("finished");
    let rows = c.ok("sessions.list", json!({"project": project})).await;
    assert_eq!(rows["sessions"][0]["status"], "finished");
    c.ok("session.seen", json!({"id": id})).await;
    let idle = c
        .wait_for(PATIENCE, |g| g.msg["params"]["data"]["status"] == "idle")
        .await;
    assert!(idle.is_some());
    let rows = c.ok("sessions.list", json!({"project": project})).await;
    assert_eq!(rows["sessions"][0]["status"], "idle");
    assert_eq!(rows["sessions"][0]["title"], "hi");
    let archived = c
        .ok(
            "sessions.list",
            json!({"project": project, "archived": true}),
        )
        .await;
    assert_eq!(archived, json!({"sessions": []}));

    let (kind, _) = c
        .fails("sessions.list", json!({"project": "000000000000"}))
        .await;
    assert_eq!(kind, "unknown_project");
    let (kind, msg) = c
        .fails(
            "projects.add",
            json!({"path": home.root.join("missing").to_str().unwrap()}),
        )
        .await;
    assert_eq!(kind, "io");
    assert!(
        msg.ends_with("missing: No such file or directory (os error 2)") || cfg!(windows),
        "{msg}"
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_saved_session_that_opens_slowly_shows_as_starting() {
    let home = Home::new("starting");
    let script = MockScript {
        models: vec![MockModel {
            model: "local/slow-27b".into(),
            open_delay_ms: 700,
            ..Default::default()
        }],
        replies: vec![echo()],
    };
    let mut c = Client::start(&home, script);
    c.hello().await;
    let p = c
        .ok(
            "projects.add",
            json!({"path": home.folder("proj").to_str().unwrap()}),
        )
        .await;
    let opened = c
        .ok(
            "session.open",
            json!({"new": {"project": p["id"], "model": "local/slow-27b"}}),
        )
        .await;
    let id = opened["id"].as_str().unwrap().to_string();
    c.ok("session.send", json!({"id": id, "text": "hi"})).await;
    c.wait_for(PATIENCE, |g| {
        g.msg["params"]["data"]["status"] == "finished"
    })
    .await
    .expect("finished");
    c.ok("session.close", json!({"id": id})).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    c.drain(Duration::ZERO).await;
    let from = c.log.len();
    c.ok(
        "session.open",
        json!({"resume": {"project": p["id"], "id": id}}),
    )
    .await;
    let seen: Vec<String> = c.log[from..]
        .iter()
        .map(|g| match g.method() {
            Some(_) => match g.msg["params"]["type"].as_str() {
                Some("status") => format!("status {}", g.msg["params"]["data"]["status"]),
                Some(t) => t.to_string(),
                None => "?".into(),
            },
            None => "reply".into(),
        })
        .collect();
    assert_eq!(
        seen,
        [
            "status \"starting\"",
            "session_opened",
            "status \"idle\"",
            "reply"
        ]
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn background_status_changes_are_limited_to_four_a_second() {
    let home = Home::new("background");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    // Twenty quick turns in a session nobody is attached to: forty status changes.
    for n in 0..20 {
        c.ok("session.send", json!({"id": id, "text": format!("m{n}")}))
            .await;
    }
    let events = c.drain(Duration::from_millis(2500)).await;
    let statuses: Vec<&common::Got> = events
        .iter()
        .filter(|g| g.msg["params"]["type"] == "status")
        .collect();
    let times: Vec<Instant> = statuses.iter().map(|g| g.at).collect();
    let most = per_second(&times);
    eprintln!(
        "40 background status changes: {} sent, at most {most} in one second",
        statuses.len()
    );
    assert!(most <= 5, "{most} status events in one second");
    assert_eq!(
        statuses.last().unwrap().msg["params"]["data"]["status"],
        "finished",
        "the latest status always arrives"
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slash_commands_come_back_as_actions_and_files_complete() {
    let home = Home::new("send");
    let proj = home.folder("proj");
    home.write("proj/src/parse.rs", "");
    home.write("proj/src/parser/number.rs", "");
    home.write("proj/README.md", "");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&proj).await;
    for (text, want) in [
        ("/help", json!({"action": "help"})),
        (
            "/theme low-light",
            json!({"action": "theme", "arg": "low-light"}),
        ),
        ("/theme", json!({"action": "theme"})),
        ("/thinking", json!({"action": "toggle_thinking"})),
        ("/rewind 2", json!({"action": "rewind", "arg": "2"})),
        ("/rewind", json!({"action": "rewind", "arg": "1"})),
        (
            "/frob",
            json!({"action": "note", "arg": "unknown command /frob (type /help)"}),
        ),
        ("/tui", json!({"action": "switch_ui"})),
        ("/quit", json!({"action": "quit"})),
        ("/plan", json!({"action": "sent"})),
        ("!true", json!({"action": "sent"})),
    ] {
        let r = c.ok("session.send", json!({"id": id, "text": text})).await;
        assert_eq!(r, want, "{text}");
    }
    let files = c
        .ok(
            "complete.files",
            json!({"id": id, "query": "src/pa", "limit": 20}),
        )
        .await;
    assert_eq!(
        files,
        json!({"items": [
            {"path": "src/parse.rs", "dir": false},
            {"path": "src/parser/", "dir": true},
            {"path": "src/parser/number.rs", "dir": false}
        ]})
    );
    let (kind, _) = c
        .fails("session.send", json!({"id": "nope", "text": "hi"}))
        .await;
    assert_eq!(kind, "unknown_session");
    c.shutdown().await;
}

#[tokio::test]
async fn hello_says_whether_there_is_a_releases_address() {
    let hello = json!({"protocol": 1, "client": {"name": "test", "version": "0"}});
    // LOW's built-in releases address (`low_core::update::RELEASES_API`): it says so.
    let home = Home::new("hello-no-releases");
    let mut c = Client::start(&home, MockScript::default());
    let mut h = c.ok("hello", hello.clone()).await;
    assert_eq!(h["has_releases"], json!(true), "{h}");
    c.shutdown().await;
    // A host without one (an older host) leaves the field out, which reads as false.
    h.as_object_mut().unwrap().remove("has_releases");
    let parsed: low_bridge::wire::Hello = serde_json::from_value(h).unwrap();
    assert!(!parsed.has_releases);
    assert_eq!(
        serde_json::to_value(&parsed).unwrap().get("has_releases"),
        None
    );

    let home = Home::new("hello-releases");
    let mut host = low_core::host::HostConfig::new(home.paths.clone());
    host.update_api = Some("http://127.0.0.1:9/releases".into());
    let mut c = Client::start_cfg(
        low_bridge::BridgeConfig {
            host,
            mock: Some(MockScript::default()),
        },
        1 << 20,
    );
    let h = c.ok("hello", hello).await;
    assert_eq!(h["has_releases"], json!(true), "{h}");
    c.shutdown().await;
}
