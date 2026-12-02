//! Sub-agents through the real host (plan-parallel-agents 3.5 and 6.2): a scripted batch
//! run by a mock session, and what must hold whatever the timing: the nodes and their final
//! statuses, each node's `task` cell, the steps `session.agent` returns, the approval's
//! `call`, the stop, the sidebar's count. Two sub-agents' events interleave by the clock,
//! so nothing is compared line by line with `agents.jsonl`.
//!
//! The mock script's `for` gives each sub-agent its own replies (its prompt is in its first
//! user message); the parent's requests take the replies without one, in order.
//!
//! No network.

mod common;

use common::{Client, Home, Mirror, PATIENCE};
use low_bridge::MockScript;
use low_bridge::mock::MockReply;
use low_bridge::wire::{AgentDetail, AgentView, PendingView, SessionUpdate};
use low_types::{AgentStatus, AgentStep, AgentStepState};
use serde_json::{Value, json};
use std::collections::HashMap;

/// The client's copy of the session's sub-agents, as section 9.10 says to keep it.
#[derive(Default)]
struct Agents {
    nodes: Vec<AgentView>,
    steps: HashMap<String, Vec<AgentStep>>,
}

impl Agents {
    fn apply(&mut self, u: &SessionUpdate) {
        if let Some(t) = u.truncate {
            self.nodes.retain(|n| n.cell.is_none_or(|c| c < t));
        }
        for n in u.agents.iter().flatten() {
            match self.nodes.iter_mut().find(|m| m.node.call == n.node.call) {
                Some(m) => *m = n.clone(),
                None => self.nodes.push(n.clone()),
            }
        }
        for s in u.agent_steps.iter().flatten() {
            let mine = self.steps.entry(s.call.clone()).or_default();
            for step in &s.steps {
                match mine.iter_mut().find(|m| m.id == step.id) {
                    Some(m) => *m = step.clone(),
                    None => mine.push(step.clone()),
                }
            }
        }
    }

    fn get(&self, call: &str) -> &AgentView {
        self.nodes
            .iter()
            .find(|n| n.node.call == call)
            .unwrap_or_else(|| panic!("no node {call}: {:?}", self.calls()))
    }

    fn calls(&self) -> Vec<&str> {
        self.nodes.iter().map(|n| n.node.call.as_str()).collect()
    }
}

/// Apply updates to `m` and `a` until `done` holds.
async fn follow(
    c: &mut Client,
    m: &mut Mirror,
    a: &mut Agents,
    done: impl Fn(&Mirror, &Agents) -> bool,
) {
    while !done(m, a) {
        let id = m.state.id.0.clone();
        let got = c
            .wait_for(PATIENCE, |g| {
                g.method() == Some("session.update") && g.msg["params"]["id"] == id.as_str()
            })
            .await
            .unwrap_or_else(|| panic!("no update for {id}; the nodes are {:?}", a.calls()));
        let u: SessionUpdate = serde_json::from_value(got.msg["params"].clone()).unwrap();
        m.apply(&u);
        a.apply(&u);
    }
}

fn idle(m: &Mirror) -> bool {
    !m.state.status.busy && m.state.cells.iter().all(|c| !c.streaming)
}

fn task(id: &str, description: &str, prompt: &str) -> low_bridge::mock::MockTool {
    low_bridge::mock::MockTool {
        name: "task".into(),
        input: json!({"description": description, "prompt": prompt}),
        id: Some(id.into()),
    }
}

fn bash(command: &str, needle: &str) -> MockReply {
    MockReply::tool(
        "bash",
        json!({"command": command, "description": "Make the marker"}),
    )
    .for_prompt(needle)
}

/// The `task` cell of `call`, by its index in the transcript.
fn task_cell(m: &Mirror, call_title: &str) -> u32 {
    m.state
        .cells
        .iter()
        .find(|c| c.title.contains(call_title))
        .unwrap_or_else(|| panic!("no cell titled {call_title}"))
        .index
}

async fn approve(c: &mut Client, id: &str, request: u64) {
    c.ok(
        "session.op",
        json!({"id": id, "op": {"type": "approval", "data": {"request": request, "decision": {"type": "allow_once"}}}}),
    )
    .await;
}

/// The sub-agent's request: its id, and the `call` and `agent` it names.
fn asking(m: &Mirror) -> Option<(u64, Option<String>, Option<String>)> {
    m.state.pending.iter().find_map(|p| match p {
        PendingView::Approval {
            id, call, agent, ..
        } => Some((id.0, call.clone(), agent.clone())),
        _ => None,
    })
}

/// What today's engine does with one sub-agent: its command's approval names the `task`
/// call that asks, the sub-agent takes its own replies (`for`), and `/agents` answers
/// the action; `session.agent` says which sessions and calls it does not know.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sub_agents_request_names_its_task_call() {
    let home = Home::new("agents-one");
    let work = home.folder("work");
    // The sub-agent's replies come first: the parent's requests pass them over.
    let script = MockScript::replies([
        bash("touch marker.txt", "Make a marker file"),
        MockReply::text("Report: marker.txt is there.").for_prompt("Make a marker file"),
        MockReply {
            tools: vec![task(
                "toolu_01",
                "Make the marker",
                "Make a marker file named marker.txt, then report.",
            )],
            ..Default::default()
        },
        MockReply::text("The sub-agent made it."),
    ]);
    let mut c = Client::start(&home, script);
    c.hello().await;
    let (_, id) = c.new_session(&work).await;
    let mut m = c.attach(&id, 200).await;
    let mut a = Agents::default();

    let action = c
        .ok("session.send", json!({"id": id, "text": "/agents"}))
        .await;
    assert_eq!(action["action"], "agents", "{action}");

    c.ok("session.send", json!({"id": id, "text": "Make the marker"}))
        .await;
    follow(&mut c, &mut m, &mut a, |m, _| asking(m).is_some()).await;
    let (request, call, agent) = asking(&m).unwrap();
    assert_eq!(call.as_deref(), Some("toolu_01"));
    assert_eq!(agent.as_deref(), Some("Make the marker"));
    approve(&mut c, &id, request).await;
    follow(&mut c, &mut m, &mut a, |m, _| {
        idle(m)
            && m.last()
                .is_some_and(|c| c.kind == low_bridge::wire::CellKind::Assistant)
    })
    .await;
    assert!(work.join("marker.txt").exists());
    assert_eq!(m.plain(m.last().unwrap().index), "The sub-agent made it.");
    // The report came back as the task's result.
    let report = c
        .ok(
            "session.cell_text",
            json!({"id": id, "index": task_cell(&m, "Make the marker")}),
        )
        .await;
    assert!(
        report["text"]
            .as_str()
            .is_some_and(|t| t.contains("marker.txt is there")),
        "{report}"
    );

    let (kind, _) = c
        .fails("session.agent", json!({"id": id, "call": "toolu_99"}))
        .await;
    assert_eq!(kind, "bad_params");
    let (kind, _) = c
        .fails(
            "session.agent",
            json!({"id": "20990101-0000-nobody", "call": "toolu_01"}),
        )
        .await;
    assert_eq!(kind, "unknown_session");
    c.ok("session.detach", json!({"id": id})).await;
    let (kind, _) = c
        .fails("session.agent", json!({"id": id, "call": "toolu_01"}))
        .await;
    assert_eq!(kind, "not_attached");
    c.shutdown().await;
}

/// The batch's checks: every node through the updates with its `task` cell, final
/// statuses, the steps `session.agent` returns (the prompt with them), the approval's
/// `call`, a stop, and the sidebar's count of live sub-agents.
async fn run_batch(calls: &[(&str, &str, &str)]) {
    let home = Home::new(&format!("agents-batch-{}", calls.len()));
    let work = home.folder("work");
    let mut replies = Vec::new();
    // The first asks to run a command; the last waits long enough to be stopped; the
    // others report at once.
    let last = calls.len() - 1;
    for (i, (_, _, prompt)) in calls.iter().enumerate() {
        if i == 0 {
            replies.push(bash("touch marker.txt", prompt));
        }
        let mut report = MockReply::text(format!("Report {i}.")).for_prompt(*prompt);
        if i == last && last > 0 {
            report.wait_ms = 60_000;
        }
        replies.push(report);
    }
    replies.push(MockReply {
        tools: calls
            .iter()
            .map(|(call, title, prompt)| task(call, title, prompt))
            .collect(),
        ..Default::default()
    });
    replies.push(MockReply::text("All reported."));
    let mut c = Client::start(&home, MockScript::replies(replies));
    c.hello().await;
    let (_, id) = c.new_session(&work).await;
    let mut m = c.attach(&id, 200).await;
    let mut a = Agents::default();
    c.ok("session.send", json!({"id": id, "text": "Look at it all"}))
        .await;

    // The first asks: its request names its call, and its node waits.
    let first = calls[0].0;
    follow(&mut c, &mut m, &mut a, |m, _| asking(m).is_some()).await;
    let (request, call, agent) = asking(&m).unwrap();
    assert_eq!(call.as_deref(), Some(first));
    assert_eq!(agent.as_deref(), Some(calls[0].1));
    follow(&mut c, &mut m, &mut a, |_, a| {
        a.nodes
            .iter()
            .any(|n| n.node.call == first && n.node.status == AgentStatus::Waiting)
    })
    .await;
    approve(&mut c, &id, request).await;
    if last > 0 {
        // The slow one runs: stop it alone.
        let slow = calls[last].0;
        follow(&mut c, &mut m, &mut a, |_, a| {
            a.nodes
                .iter()
                .any(|n| n.node.call == slow && n.node.status == AgentStatus::Running)
        })
        .await;
        c.ok(
            "session.op",
            json!({"id": id, "op": {"type": "stop_agent", "data": {"call": slow}}}),
        )
        .await;
    }
    follow(&mut c, &mut m, &mut a, |m, _| {
        idle(m)
            && m.last()
                .is_some_and(|c| c.kind == low_bridge::wire::CellKind::Assistant)
    })
    .await;

    // Every node, in call order, each on its own `task` cell, ended as it should.
    assert_eq!(
        a.calls(),
        calls.iter().map(|c| c.0).collect::<Vec<_>>(),
        "the nodes"
    );
    for (i, (call, title, _)) in calls.iter().enumerate() {
        let n = a.get(call);
        assert_eq!(n.node.title, *title);
        assert_eq!(n.node.turn, 1);
        assert_eq!(n.cell, Some(task_cell(&m, title)), "{call}'s cell");
        let want = if i == last && last > 0 {
            AgentStatus::Stopped
        } else {
            AgentStatus::Done
        };
        assert_eq!(n.node.status, want, "{call}");
        assert!(n.node.pending.is_empty(), "{call}");
    }
    let cells: Vec<Option<u32>> = a.nodes.iter().map(|n| n.cell).collect();
    let mut distinct = cells.clone();
    distinct.dedup();
    assert_eq!(distinct, cells, "one cell each");
    assert!(work.join("marker.txt").exists());

    // `session.agent`: the steps the host has, the prompt, and the updates' steps agree.
    let d: AgentDetail = serde_json::from_value(
        c.ok("session.agent", json!({"id": id, "call": first}))
            .await,
    )
    .unwrap();
    assert_eq!(d.call, first);
    assert_eq!(d.prompt.as_deref(), Some(calls[0].2));
    assert!(!d.missing);
    assert_eq!(d.steps.len(), 1, "{:?}", d.steps);
    assert_eq!(d.steps[0].title, "bash touch marker.txt");
    assert_eq!(d.steps[0].state, AgentStepState::Done);
    assert_eq!(a.steps.get(first), Some(&d.steps), "the updates' steps");

    // The sidebar counted them while they ran, and none once the turn ended.
    let counts: Vec<u64> = c
        .log
        .iter()
        .filter(|g| g.method() == Some("app.event") && g.msg["params"]["type"] == "status")
        .filter(|g| g.msg["params"]["data"]["id"] == id.as_str())
        .map(|g| status_agents(&g.msg["params"]["data"]))
        .collect();
    assert!(counts.iter().any(|n| *n > 0), "{counts:?}");
    assert_eq!(counts.last(), Some(&0), "{counts:?}");
    c.shutdown().await;
}

fn status_agents(v: &Value) -> u64 {
    v.get("agents").and_then(Value::as_u64).unwrap_or(0)
}

/// One sub-agent: until the engine tells of its node (PA-ENGINE), there is none to check.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "PA-ENGINE: the engine tells of no sub-agent node yet"]
async fn a_batch_of_one_goes_out_as_its_node_and_steps() {
    run_batch(&[(
        "toolu_01",
        "Make the marker",
        "Make a marker file named marker.txt, then report.",
    )])
    .await;
}

/// Three in one answer (un-ignored at the close, once PA-ENGINE runs batches).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "PA-ENGINE: batches"]
async fn a_batch_of_three_goes_out_as_its_nodes_steps_request_and_stop() {
    run_batch(&[
        (
            "toolu_01",
            "Make the marker",
            "Make a marker file named marker.txt, then report.",
        ),
        (
            "toolu_02",
            "Find the lexer",
            "Find where the lexer is, then report.",
        ),
        (
            "toolu_03",
            "Read the parser docs",
            "Read the parser docs, then report.",
        ),
    ])
    .await;
}
