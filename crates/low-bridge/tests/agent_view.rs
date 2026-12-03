//! A sub-agent's transcript through the real host (the plan for the sub-agent sheet, 5.2):
//! `session.agent_attach` serves it as a view of its own, addressed by the sub-agent's own
//! session id. A running one's updates follow, never with a request to answer, and end
//! with `busy` false; its cells and their text page by its id while it runs and after;
//! the session methods that act answer `unknown_session` for it; a finished one comes from
//! its log with the cells the live view gave; a queued one has no state, a removed log is
//! `missing`; the view goes with its parent's detach or close, or when another sub-agent's
//! replaces it; a hidden window holds its updates. The replies have the shapes of
//! `agents.jsonl` (which is not replayed: two sub-agents' events interleave by the clock).
//!
//! The mock script's `for` gives each sub-agent its own replies. No network.

mod common;

use common::{Client, Got, Home, Mirror, PATIENCE};
use low_bridge::MockScript;
use low_bridge::mock::{MockReply, MockTool};
use low_bridge::wire::{AgentAttached, AgentView, CellKind, PendingView, SessionUpdate};
use low_types::AgentStatus;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::Duration;

/// The nodes as the parent's updates leave them.
#[derive(Default)]
struct Nodes(HashMap<String, AgentView>);

impl Nodes {
    fn apply(&mut self, u: &SessionUpdate) {
        for n in u.agents.iter().flatten() {
            self.0.insert(n.node.call.clone(), n.clone());
        }
    }

    fn get(&self, call: &str) -> Option<&AgentView> {
        self.0.get(call)
    }

    fn status(&self, call: &str) -> Option<AgentStatus> {
        self.get(call).map(|n| n.node.status)
    }
}

fn is_update_of(g: &Got, id: &str) -> bool {
    g.method() == Some("session.update") && g.msg["params"]["id"] == id
}

fn update(g: &Got) -> SessionUpdate {
    serde_json::from_value(g.msg["params"].clone()).unwrap()
}

/// Apply the parent's updates to `m` and `nodes` until `done` holds.
async fn follow_parent(
    c: &mut Client,
    m: &mut Mirror,
    nodes: &mut Nodes,
    done: impl Fn(&Mirror, &Nodes) -> bool,
) {
    while !done(m, nodes) {
        let id = m.state.id.0.clone();
        let got = c
            .wait_for(PATIENCE, |g| is_update_of(g, &id))
            .await
            .unwrap_or_else(|| panic!("no update for {id}"));
        let u = update(&got);
        m.apply(&u);
        nodes.apply(&u);
    }
}

/// Apply the sub-agent's updates to `m` until `done` holds. None carries a request to
/// answer, or sub-agents of its own.
async fn follow_agent(c: &mut Client, m: &mut Mirror, done: impl Fn(&Mirror) -> bool) {
    while !done(m) {
        let id = m.state.id.0.clone();
        let got = c
            .wait_for(PATIENCE, |g| is_update_of(g, &id))
            .await
            .unwrap_or_else(|| panic!("no update for the sub-agent {id}: {:#?}", m.state.cells));
        let u = update(&got);
        assert!(u.pending.is_none(), "its requests are the parent's: {u:?}");
        assert!(u.agents.is_none() && u.agent_steps.is_none(), "{u:?}");
        m.apply(&u);
    }
}

/// No update for `id` within `wait` (the others stay queued).
async fn quiet(c: &mut Client, id: &str, wait: Duration) {
    if let Some(g) = c.wait_for(wait, |g| is_update_of(g, id)).await {
        panic!("an update for {id}: {}", g.msg);
    }
}

fn idle(m: &Mirror) -> bool {
    !m.state.status.busy
        && m.state.cells.iter().all(|c| !c.streaming)
        && m.last().is_some_and(|c| c.kind == CellKind::Assistant)
}

fn task(id: &str, description: &str, prompt: &str) -> MockTool {
    MockTool {
        name: "task".into(),
        input: json!({"description": description, "prompt": prompt}),
        id: Some(id.into()),
    }
}

/// The sub-agent's request: its id and the `task` call it names.
fn asking(m: &Mirror) -> Option<(u64, Option<String>)> {
    m.state.pending.iter().find_map(|p| match p {
        PendingView::Approval { id, call, .. } => Some((id.0, call.clone())),
        _ => None,
    })
}

async fn attach_agent(c: &mut Client, id: &str, call: &str, window: u32) -> Value {
    c.ok(
        "session.agent_attach",
        json!({"id": id, "call": call, "window": window}),
    )
    .await
}

/// The cells without what differs between two views of the same conversation: the
/// versions each view hands out, and how long reasoning took (timed by the view while it
/// watched, by the engine in the log).
fn plain(cells: &[low_bridge::wire::Cell]) -> Vec<Value> {
    cells
        .iter()
        .map(|c| {
            let mut v = serde_json::to_value(c).unwrap();
            let o = v.as_object_mut().unwrap();
            o.remove("version");
            o.remove("elapsed_ms");
            v
        })
        .collect()
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

/// `agents.jsonl`'s answer to its `session.agent_attach` of `call`.
fn recorded(call: &str) -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/bridge/agents.jsonl");
    let lines: Vec<Value> = std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let asked = lines
        .iter()
        .find(|l| {
            l["dir"] == "c2h"
                && l["msg"]["method"] == "session.agent_attach"
                && l["msg"]["params"]["call"] == call
        })
        .unwrap_or_else(|| panic!("agents.jsonl attaches no {call}"));
    let id = &asked["msg"]["id"];
    lines
        .iter()
        .find(|l| l["dir"] == "h2c" && l["msg"]["id"] == *id)
        .map(|l| l["msg"].clone())
        .unwrap()
}

/// Makes the marker file, in sh and in cmd alike.
const MARK: &str = "echo made> marker.txt";
const MAKE: &str = "Make a marker file named marker.txt, then report.";

/// A running sub-agent: attached while it waits for the model, it shows its command
/// waiting for the parent's answer without a request to answer, streams by its own id
/// (held while the window is hidden) and ends with `busy` false; it pages by its id then
/// and after its batch; it cannot be acted on by its id; read again from its log it has
/// the same cells; and it goes when its parent is detached.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_running_sub_agent_is_a_read_only_view_of_its_own() {
    let home = Home::new("agent-view-live");
    let work = home.folder("work");
    let report: String = std::iter::once("Report: marker.txt is there.".to_string())
        .chain((0..18).map(|i| format!(" Line {i} of the marker holds one word.")))
        .collect();
    let mut first = MockReply::tool(
        "bash",
        json!({"command": MARK, "description": "Make the marker"}),
    )
    .for_prompt(MAKE);
    // Long enough to attach before the command is asked for.
    first.wait_ms = 1000;
    let script = MockScript::replies([
        first,
        // About two seconds of streaming.
        MockReply::text(report.clone())
            .for_prompt(MAKE)
            .chunked(8, 25),
        MockReply {
            tools: vec![task("toolu_01", "Make the marker", MAKE)],
            ..Default::default()
        },
        MockReply::text("The sub-agent made it."),
    ]);
    let mut c = Client::start(&home, script);
    c.hello().await;
    let (_, id) = c.new_session(&work).await;
    let mut m = c.attach(&id, 200).await;
    let mut nodes = Nodes::default();
    c.ok("session.send", json!({"id": id, "text": "Make the marker"}))
        .await;

    // It runs, its first request to the model under way.
    follow_parent(&mut c, &mut m, &mut nodes, |_, n| {
        n.get("toolu_01").is_some_and(|n| n.node.session.is_some())
    })
    .await;
    let session = nodes.get("toolu_01").unwrap().node.session.clone().unwrap();

    let raw = attach_agent(&mut c, &id, "toolu_01", 200).await;
    assert_eq!(
        keys(&raw),
        keys(&recorded("toolu_02")["result"]),
        "a live one's shape"
    );
    let a: AgentAttached = serde_json::from_value(raw).unwrap();
    assert_eq!(a.call, "toolu_01");
    assert!(a.live && !a.missing);
    assert_eq!(a.session.as_ref(), Some(&session));
    let state = a.state.unwrap();
    assert_eq!(state.id, session);
    assert_eq!(state.seq, 0);
    assert!(state.status.busy);
    assert!(state.pending.is_empty(), "{:?}", state.pending);
    assert!(state.agents.is_empty());
    assert_eq!(state.cells[0].kind, CellKind::User);
    assert_eq!(state.cells[0].text, MAKE, "its task is the first user cell");
    let child = session.0.clone();
    let mut sub = Mirror::new(state);

    // Its command waits for an answer in the parent's chat: here it only waits.
    follow_parent(&mut c, &mut m, &mut nodes, |m, _| asking(m).is_some()).await;
    let (request, call) = asking(&m).unwrap();
    assert_eq!(call.as_deref(), Some("toolu_01"));
    follow_agent(&mut c, &mut sub, |m| {
        m.state.status.phase == low_bridge::wire::Phase::Waiting
            && m.state
                .cells
                .iter()
                .any(|c| c.kind == CellKind::Tool && c.title.contains(MARK))
    })
    .await;
    assert!(sub.state.pending.is_empty());

    // Read-only: what acts on a session answers `unknown_session` for its id.
    let approval = json!({"type": "approval", "data": {"request": request, "decision": {"type": "allow_once"}}});
    for (method, params) in [
        ("session.send", json!({"id": child, "text": "Go on"})),
        ("session.op", json!({"id": child, "op": approval})),
        ("session.diff", json!({"id": child, "path": "marker.txt"})),
        ("session.visible", json!({"id": child, "visible": false})),
        ("session.attach", json!({"id": child, "window": 200})),
        ("session.agent", json!({"id": child, "call": "toolu_01"})),
    ] {
        let (kind, _) = c.fails(method, params).await;
        assert_eq!(kind, "unknown_session", "{method}");
    }

    // Answered in the parent's chat: the sub-agent goes on, and its answer streams.
    c.ok("session.op", json!({"id": id, "op": approval})).await;
    let streaming = |m: &Mirror| {
        m.last()
            .is_some_and(|c| c.kind == CellKind::Assistant && c.streaming && c.text_len > 0)
    };
    follow_agent(&mut c, &mut sub, streaming).await;

    // A hidden window: nothing for it while it streams on.
    c.ok("ui.visible", json!({"visible": false})).await;
    for g in c.drain(Duration::from_millis(100)).await {
        if is_update_of(&g, &child) {
            sub.apply(&update(&g));
        } else if is_update_of(&g, &id) {
            let u = update(&g);
            m.apply(&u);
            nodes.apply(&u);
        }
    }
    let hidden_at = sub.last().map(|c| (c.text_len, c.streaming)).unwrap();
    quiet(&mut c, &child, Duration::from_millis(400)).await;
    let before = sub.state.seq;
    c.ok("ui.visible", json!({"visible": true})).await;
    follow_agent(&mut c, &mut sub, |m| m.state.seq > before).await;
    if hidden_at.1 {
        assert!(
            sub.last().unwrap().text_len > hidden_at.0,
            "it caught up with what streamed while hidden"
        );
    }

    // It ends with `busy` false.
    follow_agent(&mut c, &mut sub, idle).await;
    assert!(!sub.state.status.busy);
    assert_eq!(sub.state.status.phase, low_bridge::wire::Phase::Idle);
    let last = sub.last().unwrap().index;
    let text = c
        .ok("session.cell_text", json!({"id": child, "index": last}))
        .await;
    assert_eq!(text["text"], report.as_str());
    let page = c
        .ok(
            "session.cells",
            json!({"id": child, "before": 1, "limit": 10}),
        )
        .await;
    assert_eq!(page["cells"][0]["text"], MAKE);

    // The batch ends and the child's engine stops: the view stays for paging, quiet.
    follow_parent(&mut c, &mut m, &mut nodes, |m, n| {
        idle(m) && n.status("toolu_01") == Some(AgentStatus::Done)
    })
    .await;
    assert!(work.join("marker.txt").exists());
    quiet(&mut c, &child, Duration::from_millis(300)).await;
    assert!(!sub.state.status.busy);
    let text = c
        .ok("session.cell_text", json!({"id": child, "index": last}))
        .await;
    assert_eq!(text["text"], report.as_str());
    let page = c
        .ok(
            "session.cells",
            json!({"id": child, "before": 1, "limit": 10}),
        )
        .await;
    assert_eq!(page["cells"][0]["text"], MAKE);

    // Read from its log, it has the cells the live view gave, and sends nothing.
    let raw = attach_agent(&mut c, &id, "toolu_01", 200).await;
    assert_eq!(
        keys(&raw),
        keys(&recorded("toolu_01")["result"]),
        "a finished one's shape"
    );
    let a: AgentAttached = serde_json::from_value(raw).unwrap();
    assert!(!a.live && !a.missing);
    assert_eq!(a.session.as_ref(), Some(&session));
    let saved = a.state.unwrap();
    assert_eq!(saved.id, session);
    assert!(!saved.status.busy);
    assert!(saved.pending.is_empty());
    assert_eq!(saved.total_cells, sub.state.total_cells);
    assert_eq!(plain(&saved.cells), plain(&sub.state.cells));
    quiet(&mut c, &child, Duration::from_millis(300)).await;
    // A small window pages by its id.
    let a: AgentAttached =
        serde_json::from_value(attach_agent(&mut c, &id, "toolu_01", 1).await).unwrap();
    let saved = a.state.unwrap();
    assert_eq!(saved.cells.len(), 1);
    let page = c
        .ok(
            "session.cells",
            json!({"id": child, "before": saved.cells[0].index, "limit": 500}),
        )
        .await;
    let earlier: Vec<low_bridge::wire::Cell> =
        serde_json::from_value(page["cells"].clone()).unwrap();
    let mut all = earlier;
    all.extend(saved.cells);
    assert_eq!(plain(&all), plain(&sub.state.cells));

    // Detaching the parent detaches it too.
    c.ok("session.detach", json!({"id": id})).await;
    for (method, params) in [
        (
            "session.cells",
            json!({"id": child, "before": 1, "limit": 1}),
        ),
        ("session.cell_text", json!({"id": child, "index": 0})),
    ] {
        let (kind, _) = c.fails(method, params).await;
        assert_eq!(kind, "not_attached", "{method}");
    }
    c.shutdown().await;
}

/// A queued sub-agent has no session and no state; one whose log is gone is `missing`;
/// a call that is none, a parent not attached and a session not open are refused; and the
/// view goes when another sub-agent's replaces it and when its parent closes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_missing_and_refused_and_the_view_goes_with_its_parent() {
    let home = Home::new("agent-view-states");
    let work = home.folder("work");
    // One at a time: the second waits while the first does.
    std::fs::create_dir_all(home.paths.config_file().parent().unwrap()).unwrap();
    std::fs::write(home.paths.config_file(), "[agents]\nparallel = 1\n").unwrap();
    const ONE: &str = "Read the notes, then report.";
    const TWO: &str = "Count the words, then report.";
    let mut slow = MockReply::text("Report one.").for_prompt(ONE);
    slow.wait_ms = 1500;
    let script = MockScript::replies([
        slow,
        MockReply::text("Report two.").for_prompt(TWO),
        MockReply {
            tools: vec![
                task("toolu_01", "Read the notes", ONE),
                task("toolu_02", "Count the words", TWO),
            ],
            ..Default::default()
        },
        MockReply::text("Both reported."),
    ]);
    let mut c = Client::start(&home, script);
    c.hello().await;
    let (_, id) = c.new_session(&work).await;
    let mut m = c.attach(&id, 200).await;
    let mut nodes = Nodes::default();
    c.ok("session.send", json!({"id": id, "text": "Read and count"}))
        .await;

    // Queued: no session, no state, not live.
    follow_parent(&mut c, &mut m, &mut nodes, |_, n| {
        n.status("toolu_01") == Some(AgentStatus::Running)
            && n.status("toolu_02") == Some(AgentStatus::Queued)
    })
    .await;
    let raw = attach_agent(&mut c, &id, "toolu_02", 200).await;
    assert_eq!(raw, json!({"call": "toolu_02", "live": false}));
    assert_eq!(keys(&raw), keys(&recorded("toolu_04")["result"]));

    follow_parent(&mut c, &mut m, &mut nodes, |m, n| {
        idle(m)
            && n.status("toolu_01") == Some(AgentStatus::Done)
            && n.status("toolu_02") == Some(AgentStatus::Done)
    })
    .await;

    // Started and ended since: from its log, quiet.
    let a: AgentAttached =
        serde_json::from_value(attach_agent(&mut c, &id, "toolu_02", 200).await).unwrap();
    assert!(!a.live && !a.missing);
    let two = a.session.clone().unwrap();
    assert_eq!(
        Some(&two),
        nodes.get("toolu_02").unwrap().node.session.as_ref()
    );
    let state = a.state.unwrap();
    assert_eq!(state.cells[0].text, TWO);
    let last = state.cells.last().unwrap();
    assert_eq!(last.kind, CellKind::Assistant);
    let text = c
        .ok(
            "session.cell_text",
            json!({"id": two.0, "index": last.index}),
        )
        .await;
    assert_eq!(text["text"], "Report two.");
    quiet(&mut c, &two.0, Duration::from_millis(300)).await;

    // Its log removed: `missing`, its session, no state; the other's view went.
    let log = nodes.get("toolu_01").unwrap().node.log.clone().unwrap();
    std::fs::remove_file(&log).unwrap();
    let raw = attach_agent(&mut c, &id, "toolu_01", 200).await;
    assert_eq!(keys(&raw), keys(&recorded("toolu_03")["result"]));
    let a: AgentAttached = serde_json::from_value(raw).unwrap();
    assert!(a.missing && !a.live && a.state.is_none());
    assert_eq!(a.session, nodes.get("toolu_01").unwrap().node.session);
    let (kind, _) = c
        .fails(
            "session.cells",
            json!({"id": two.0, "before": 1, "limit": 1}),
        )
        .await;
    assert_eq!(kind, "not_attached", "attaching another replaced the view");

    // Refused: a call that is none (as recorded), a session not open.
    let recorded_error = &recorded("toolu_99")["error"];
    let (kind, message) = c
        .fails(
            "session.agent_attach",
            json!({"id": id, "call": "toolu_99", "window": 200}),
        )
        .await;
    assert_eq!(kind, recorded_error["kind"].as_str().unwrap());
    assert_eq!(message, recorded_error["message"].as_str().unwrap());
    let (kind, _) = c
        .fails(
            "session.agent_attach",
            json!({"id": "20990101-0000-nobody", "call": "toolu_01", "window": 200}),
        )
        .await;
    assert_eq!(kind, "unknown_session");

    // The parent not attached.
    c.ok("session.detach", json!({"id": id})).await;
    let (kind, _) = c
        .fails(
            "session.agent_attach",
            json!({"id": id, "call": "toolu_02", "window": 200}),
        )
        .await;
    assert_eq!(kind, "not_attached");

    // Closing the parent closes its sub-agent's view.
    c.attach(&id, 200).await;
    attach_agent(&mut c, &id, "toolu_02", 200).await;
    c.ok(
        "session.cells",
        json!({"id": two.0, "before": 1, "limit": 1}),
    )
    .await;
    // Not a session to close by its own id.
    let (kind, _) = c.fails("session.close", json!({"id": two.0})).await;
    assert_eq!(kind, "unknown_session");
    c.ok("session.close", json!({"id": id})).await;
    let (kind, _) = c
        .fails("session.cell_text", json!({"id": two.0, "index": 0}))
        .await;
    assert_eq!(kind, "not_attached");
    let (kind, _) = c
        .fails(
            "session.agent_attach",
            json!({"id": id, "call": "toolu_02", "window": 200}),
        )
        .await;
    assert_eq!(kind, "unknown_session");
    c.shutdown().await;
}
