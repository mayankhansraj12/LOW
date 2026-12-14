//! Long histories and kept sessions through the real host (plan-seamless-transcript 3.2 and
//! 4.1): a saved session of 5,005 cells (`low_view::fixtures::long_session(715)`, R5K)
//! attached and paged back to its first cell, and a kept session parked with
//! `session.visible` and shown again. A temporary `LOW_HOME`, the mock model, no network.
//!
//! The perf tests are ignored: `cargo test -p low-bridge --profile perf --test paging --
//! --ignored --test-threads=1` (targets of plan section 2, G9: an attach of R5K within
//! 25 ms, a page of 200 within 5 ms, from request to reply as this client sees it, its
//! own reading of the reply included). Run together, the two hosts share the machine.

mod common;

use common::{Client, Home, Mirror, PATIENCE};
use low_bridge::mock::MockReply;
use low_bridge::wire::{CellKind, CellPatch, SessionState, SessionUpdate};
use low_bridge::{BridgeConfig, MockScript};
use low_core::host::HostConfig;
use low_core::session::{Record, SessionLog};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;
use tokio::time::Instant;

fn echo() -> MockReply {
    MockReply {
        echo: true,
        repeat: true,
        ..Default::default()
    }
}

/// The turn is over, `total` cells long, and every cell held is settled.
fn settled(m: &Mirror, total: u32) -> bool {
    !m.state.status.busy
        && m.state.total_cells == total
        && m.state.cells.iter().all(|c| !c.streaming)
}

/// Updates for `id` among `got`.
fn updates_of<'a>(got: &'a [common::Got], id: &str) -> Vec<&'a common::Got> {
    got.iter()
        .filter(|g| g.method() == Some("session.update") && g.msg["params"]["id"] == id)
        .collect()
}

/// Wait for the host to say the session's turn finished (the sidebar's status).
async fn finished(c: &mut Client, id: &str) {
    let got = c
        .wait_for(PATIENCE, |g| {
            g.method() == Some("app.event")
                && g.msg["params"]["data"]["id"] == id
                && g.msg["params"]["data"]["status"] == "finished"
        })
        .await;
    assert!(got.is_some(), "the turn never finished");
}

fn indices(page: &Value) -> Vec<u32> {
    page["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["index"].as_u64().unwrap() as u32)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_parked_session_gets_no_updates_then_one_with_the_net_change() {
    let home = Home::new("park");
    let reply = MockReply {
        chunk: Some(2),
        delay_ms: 10,
        repeat: true,
        ..MockReply::text("streaming while it is parked")
    };
    let mut c = Client::start(&home, MockScript::replies([reply]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let mut m = c.attach(&id, 200).await;
    c.ok("session.send", json!({"id": id, "text": "first"}))
        .await;
    c.follow(&mut m, |m| settled(m, 2)).await;
    let rest = c.drain(Duration::from_millis(200)).await;
    for g in updates_of(&rest, &id) {
        m.apply(&serde_json::from_value(g.msg["params"].clone()).unwrap());
    }
    let seq = m.state.seq;

    // Parked: the turn runs and the sidebar hears of it, but the session gets no update.
    assert_eq!(
        c.ok("session.visible", json!({"id": id, "visible": false}))
            .await,
        json!({})
    );
    c.ok("session.send", json!({"id": id, "text": "second"}))
        .await;
    finished(&mut c, &id).await;
    let quiet = c.drain(Duration::from_millis(300)).await;
    assert!(
        updates_of(&quiet, &id).is_empty(),
        "no update while parked: {quiet:?}"
    );

    // Shown: one update with all of it, numbered next.
    assert_eq!(
        c.ok("session.visible", json!({"id": id, "visible": true}))
            .await,
        json!({})
    );
    c.follow(&mut m, |m| settled(m, 4)).await;
    assert_eq!(m.state.seq, seq + 1, "one catch-up update");
    assert_eq!(m.kinds()[2..], [CellKind::User, CellKind::Assistant]);
    assert_eq!(m.state.cells[2].text, "second");
    assert_eq!(m.plain(3), "streaming while it is parked");
    let more = c.drain(Duration::from_millis(200)).await;
    assert!(updates_of(&more, &id).is_empty(), "{more:?}");

    // Shown with nothing changed (again, or after a park): no update.
    c.ok("session.visible", json!({"id": id, "visible": true}))
        .await;
    c.ok("session.visible", json!({"id": id, "visible": false}))
        .await;
    c.ok("session.visible", json!({"id": id, "visible": true}))
        .await;
    let more = c.drain(Duration::from_millis(300)).await;
    assert!(updates_of(&more, &id).is_empty(), "{more:?}");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pages_fetched_before_parking_stay_held() {
    let home = Home::new("park-pages");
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
        c.follow(&mut m, |m| settled(m, 2 * n)).await;
    }
    c.ok("session.detach", json!({"id": id})).await;

    // Cells 5 to 7, then a page of 2 to 4.
    let state = c.ok("session.attach", json!({"id": id, "window": 3})).await;
    let mut m = Mirror::new(serde_json::from_value::<SessionState>(state).unwrap());
    let page = c
        .ok("session.cells", json!({"id": id, "before": 5, "limit": 3}))
        .await;
    assert_eq!(indices(&page), [2, 3, 4]);
    let cells: Vec<_> = serde_json::from_value(page["cells"].clone()).unwrap();
    m.state.cells.splice(0..0, cells);
    // The earlier turns' news, and nothing for this view.
    let before = c.drain(Duration::from_millis(100)).await;
    assert!(updates_of(&before, &id).is_empty(), "{before:?}");

    // Parked while a turn runs, then shown.
    c.ok("session.visible", json!({"id": id, "visible": false}))
        .await;
    c.ok("session.send", json!({"id": id, "text": "message 5"}))
        .await;
    finished(&mut c, &id).await;
    c.ok("session.visible", json!({"id": id, "visible": true}))
        .await;
    let got = c
        .wait_for(PATIENCE, |g| {
            g.method() == Some("session.update") && g.msg["params"]["id"] == id.as_str()
        })
        .await
        .expect("the catch-up update");
    let u: SessionUpdate = serde_json::from_value(got.msg["params"].clone()).unwrap();
    // The view is the one before the park: nothing the client holds is sent again, and
    // nothing is cut.
    assert_eq!(u.seq, 1);
    assert_eq!(u.truncate, None);
    for p in &u.cells {
        let index = match p {
            CellPatch::Put { cell } => cell.index,
            CellPatch::Append { index, .. }
            | CellPatch::Blocks { index, .. }
            | CellPatch::Meta { index, .. } => *index,
        };
        assert!(index >= 8, "a held cell sent again: {p:?}");
    }
    m.apply(&u);
    c.follow(&mut m, |m| settled(m, 10)).await;
    assert_eq!(m.state.seq, 1, "one update brings the turn");

    // The walk goes on below the page held.
    let page = c
        .ok("session.cells", json!({"id": id, "before": 2, "limit": 3}))
        .await;
    assert_eq!(indices(&page), [0, 1], "the start");
    let cells: Vec<_> = serde_json::from_value(page["cells"].clone()).unwrap();
    m.state.cells.splice(0..0, cells);
    let held: Vec<u32> = m.state.cells.iter().map(|c| c.index).collect();
    assert_eq!(held, (0..10).collect::<Vec<_>>());
    // What the client holds is the session, as a fresh attach has it.
    let fresh = c.attach(&id, 200).await;
    let strip = |m: &Mirror| -> Vec<Value> {
        m.state
            .cells
            .iter()
            .map(|c| {
                let mut v = serde_json::to_value(c).unwrap();
                v.as_object_mut().unwrap().remove("version");
                v
            })
            .collect()
    };
    assert_eq!(strip(&m), strip(&fresh));
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_parked_view_is_dropped_after_the_hibernation_time() {
    let home = Home::new("park-expire");
    let after = Duration::from_millis(600);
    let mut host = HostConfig::new(home.paths.clone());
    host.hibernate_after = Some(after);
    let cfg = BridgeConfig {
        host,
        mock: Some(MockScript::replies([echo()])),
    };
    let mut c = Client::start_cfg(cfg, 1 << 20);
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let mut m = c.attach(&id, 200).await;
    c.ok("session.send", json!({"id": id, "text": "hello"}))
        .await;
    c.follow(&mut m, |m| settled(m, 2)).await;

    // On screen, it stays however long.
    tokio::time::sleep(after * 3 / 2).await;
    c.ok("session.visible", json!({"id": id, "visible": true}))
        .await;

    // Parked, it goes once the host would let an idle engine go. Parking again does not
    // put that off.
    let parked = Instant::now();
    c.ok("session.visible", json!({"id": id, "visible": false}))
        .await;
    let gone = loop {
        match c
            .call("session.visible", json!({"id": id, "visible": false}))
            .await
        {
            Ok(_) => {
                assert!(parked.elapsed() < PATIENCE, "the parked view never went");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(e) => break e,
        }
    };
    let took = parked.elapsed();
    assert_eq!(gone["kind"], "not_attached", "{gone}");
    assert!(took >= after && took < after * 2, "dropped after {took:?}");
    let (kind, msg) = c
        .fails("session.visible", json!({"id": id, "visible": true}))
        .await;
    assert_eq!(
        (kind.as_str(), msg),
        ("not_attached", format!("session {id} is not attached"))
    );
    let (kind, _) = c
        .fails("session.cells", json!({"id": id, "before": 1, "limit": 1}))
        .await;
    assert_eq!(kind, "not_attached");

    // The app attaches again, to the same history (the engine woken if it hibernated).
    let again = c.attach(&id, 200).await;
    assert_eq!(again.state.seq, 0);
    assert_eq!(again.state.total_cells, 2);
    assert_eq!(again.state.cells[0].text, "hello");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn park_and_show_keep_their_order() {
    let home = Home::new("park-order");
    let reply = MockReply {
        chunk: Some(4),
        delay_ms: 5,
        repeat: true,
        ..MockReply::text("an answer of some length")
    };
    let mut c = Client::start(&home, MockScript::replies([reply]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let mut m = c.attach(&id, 200).await;

    // Sent at once, answered in the order sent (a reply out of order fails `reply`), and
    // the last one holds: shown.
    let mut sent = Vec::new();
    for visible in [false, true, false, true, false, true] {
        sent.push(
            c.send("session.visible", json!({"id": id, "visible": visible}))
                .await,
        );
    }
    for n in sent {
        assert_eq!(c.reply(n).await.unwrap(), json!({}));
    }
    c.ok("session.send", json!({"id": id, "text": "one"})).await;
    c.follow(&mut m, |m| settled(m, 2)).await;

    // The same ending parked: nothing comes until it is shown.
    let mut sent = Vec::new();
    for visible in [true, false, true, false] {
        sent.push(
            c.send("session.visible", json!({"id": id, "visible": visible}))
                .await,
        );
    }
    // A page asked between a park and a show is answered between them.
    let page = c
        .send("session.cells", json!({"id": id, "before": 1, "limit": 1}))
        .await;
    for n in sent {
        assert_eq!(c.reply(n).await.unwrap(), json!({}));
    }
    assert_eq!(indices(&c.reply(page).await.unwrap()), [0]);
    let rest = c.drain(Duration::from_millis(200)).await;
    for g in updates_of(&rest, &id) {
        m.apply(&serde_json::from_value(g.msg["params"].clone()).unwrap());
    }
    let seq = m.state.seq;
    c.ok("session.send", json!({"id": id, "text": "two"})).await;
    finished(&mut c, &id).await;
    let quiet = c.drain(Duration::from_millis(300)).await;
    assert!(updates_of(&quiet, &id).is_empty(), "{quiet:?}");
    c.ok("session.visible", json!({"id": id, "visible": true}))
        .await;
    c.follow(&mut m, |m| settled(m, 4)).await;
    assert_eq!(m.state.seq, seq + 1);
    c.shutdown().await;
}

// ---------------------------------------------------------------------------------------
// R5K
// ---------------------------------------------------------------------------------------

/// The long session saved in `folder`'s project, as the engine would have written it:
/// its id.
fn save_long_session(home: &Home, folder: &Path, turns: usize) -> String {
    let snap = low_view::fixtures::long_session(turns);
    let id = snap.session.id.clone();
    let log = home
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(folder))
        .join(format!("{id}.jsonl"));
    let mut w = SessionLog::open(&log).unwrap();
    w.append(&Record::Session {
        shell: None,
        v: 1,
        id: id.clone(),
        cwd: folder.display().to_string(),
        created: "2026-12-03 09:00".into(),
        model: "mock/demo".into(),
        low: env!("CARGO_PKG_VERSION").into(),
        profile: None,
        forked_from: None,
    })
    .unwrap();
    for item in snap.items {
        w.append(&Record::Item { item }).unwrap();
    }
    id.0
}

/// A host with R5K saved and open: (client, session id).
async fn r5k(home: &Home) -> (Client, String) {
    let folder = home.folder("parsekit");
    let mut c = Client::start(home, MockScript::replies([echo()]));
    c.hello().await;
    let p = c
        .ok("projects.add", json!({"path": folder.to_str().unwrap()}))
        .await;
    let id = save_long_session(home, &folder, 715);
    c.ok(
        "session.open",
        json!({"resume": {"project": p["id"], "id": id}}),
    )
    .await;
    (c, id)
}

/// Each cell's kind, as `long_session`'s turns make them.
const TURN: [CellKind; 7] = [
    CellKind::User,
    CellKind::Thinking,
    CellKind::Assistant,
    CellKind::Tool,
    CellKind::Tool,
    CellKind::Tool,
    CellKind::Assistant,
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_session_attaches_with_its_last_cells_and_pages_back_to_the_first() {
    let home = Home::new("r5k");
    let (mut c, id) = r5k(&home).await;
    let state = c
        .ok("session.attach", json!({"id": id, "window": 200}))
        .await;
    let state: SessionState = serde_json::from_value(state).unwrap();
    assert_eq!(state.total_cells, 5_005);
    let held: Vec<u32> = state.cells.iter().map(|c| c.index).collect();
    assert_eq!(held, (4_805..5_005).collect::<Vec<_>>());

    // Pages of 200 down to the first cell: every cell once, in order, as replayed.
    let mut cells = state.cells;
    let mut pages = 0;
    while cells[0].index > 0 {
        let before = cells[0].index;
        let page = c
            .ok(
                "session.cells",
                json!({"id": id, "before": before, "limit": 200}),
            )
            .await;
        let page: Vec<low_bridge::wire::Cell> =
            serde_json::from_value(page["cells"].clone()).unwrap();
        assert_eq!(page.len() as u32, before.min(200), "below {before}");
        assert_eq!(page.last().unwrap().index, before - 1);
        cells.splice(0..0, page);
        pages += 1;
    }
    assert_eq!(pages, 25, "24 pages of 200 and one of 5");
    let all: Vec<u32> = cells.iter().map(|c| c.index).collect();
    assert_eq!(all, (0..5_005).collect::<Vec<_>>());
    for c in &cells {
        assert_eq!(c.kind, TURN[c.index as usize % 7], "cell {}", c.index);
    }
    assert!(cells[0].text.starts_with("Turn 1: "), "{}", cells[0].text);
    assert!(!cells[6].blocks.is_empty(), "an answer's markdown is sent");
    // Nothing is below the first cell.
    let page = c
        .ok(
            "session.cells",
            json!({"id": id, "before": 0, "limit": 200}),
        )
        .await;
    assert_eq!(indices(&page), Vec::<u32>::new());
    c.shutdown().await;
}

/// The median of `times`, and the largest.
fn median_max(times: &mut [Duration]) -> (Duration, Duration) {
    times.sort();
    (times[times.len() / 2], times[times.len() - 1])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "perf: cargo test -p low-bridge --profile perf --test paging -- --ignored --test-threads=1"]
async fn perf_an_attach_of_r5k_within_25_ms() {
    let home = Home::new("r5k-attach-perf");
    let (mut c, id) = r5k(&home).await;
    let mut times = Vec::new();
    for _ in 0..9 {
        let t = Instant::now();
        let state = c
            .ok("session.attach", json!({"id": id, "window": 200}))
            .await;
        times.push(t.elapsed());
        assert_eq!(state["total_cells"], 5_005);
    }
    let first = times[0];
    let (median, max) = median_max(&mut times);
    eprintln!("session.attach of R5K: first {first:?}, median {median:?}, max {max:?}");
    assert!(
        median <= Duration::from_millis(25),
        "an attach of R5K took {median:?}"
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "perf: cargo test -p low-bridge --profile perf --test paging -- --ignored --test-threads=1"]
async fn perf_a_page_of_200_within_5_ms() {
    let home = Home::new("r5k-page-perf");
    let (mut c, id) = r5k(&home).await;
    c.ok("session.attach", json!({"id": id, "window": 200}))
        .await;
    let mut times = Vec::new();
    let mut before = 4_805;
    while before >= 200 {
        let t = Instant::now();
        let page = c
            .ok(
                "session.cells",
                json!({"id": id, "before": before, "limit": 200}),
            )
            .await;
        times.push(t.elapsed());
        assert_eq!(indices(&page).len(), 200);
        before -= 200;
    }
    let (median, max) = median_max(&mut times);
    eprintln!(
        "session.cells of 200 on R5K: {} pages, median {median:?}, max {max:?}",
        times.len()
    );
    assert!(
        median <= Duration::from_millis(5),
        "a page of 200 took {median:?}"
    );
    c.shutdown().await;
}
