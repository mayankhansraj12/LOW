//! Several sub-agents at once (plan-parallel-agents 2.3 to 2.9, 6.1): a batch of adjacent
//! `task` calls runs together up to `[agents] parallel`, queues the rest in call order and
//! gives its results back in call order; approvals from several sub-agents queue, each
//! named, and the session's rules answer what they allow; one sub-agent stops alone, or
//! all with the turn; the turn's limits, a provider's rate limit and the plan's usage
//! limit stop what runs and start nothing more; commands that may write take turns.
//!
//! Each sub-agent's requests go to its own scripted model, picked by its prompt
//! ([`support::by_task`]). No network, a temporary `LOW_HOME`.

#[path = "support/subagents.rs"]
mod support;

use low_core::config::{Config, Paths, SamplingProfiles};
use low_core::engine::{EngineConfig, EngineHandle, project_key, spawn};
use low_core::permissions::AutoBasis;
use low_providers::mock::{MockProvider, MockReply};
use low_providers::{Provider, ProviderError};
use low_types::{
    AgentLimit, AgentNode, AgentPhase, AgentStatus, AgentStepState, ApprovalRequest, ContentBlock,
    Decision, Event, ModelRef, Op, PermissionMode, ProviderKind, StopReason, ToolSummary,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use support::{Scripted, Step, by_task};
use tokio::sync::mpsc;

const PATIENCE: Duration = Duration::from_secs(20);

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "low-agents-parallel-{name}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn config(provider: Arc<dyn Provider>, cwd: &Path, headless: bool) -> EngineConfig {
    let home = cwd.join(".lowhome");
    EngineConfig {
        profile: Default::default(),
        skills: Vec::new(),
        kind: ProviderKind::Mock,
        provider,
        model: "mock-model".into(),
        model_ref: ModelRef::new("mock", "mock-model"),
        window: 32_768,
        max_output: 1024,
        thinking: None,
        sampling: SamplingProfiles::default(),
        reasoning: None,
        mode: PermissionMode::Ask,
        auto_allowed: false,
        auto_basis: AutoBasis::None,
        allow_all_acked: Default::default(),
        trusted: false,
        cwd: cwd.to_path_buf(),
        config: Config::default(),
        paths: Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None),
        headless,
        max_steps: 10,
        read_tps: Some(1000.0),
        strict_history: false,
        system_extra: None,
        server: None,
        resume: None,
        pricing: Some(low_core::pricing::fixed(1.0, 2.0)),
        sandbox_roots: Vec::new(),
    }
}

/// An answer with these calls, in order.
fn calls(list: &[(&str, &str, Value)]) -> MockReply {
    MockReply {
        blocks: list
            .iter()
            .map(|(id, name, input)| ContentBlock::ToolUse {
                id: (*id).into(),
                name: (*name).into(),
                raw: Some(input.to_string()),
                input: input.clone(),
            })
            .collect(),
        stop: StopReason::ToolUse,
    }
}

fn task(id: &str, description: &str, prompt: &str) -> (String, String, Value) {
    (
        id.into(),
        "task".into(),
        json!({"description": description, "prompt": prompt}),
    )
}

fn answer(list: &[(String, String, Value)]) -> MockReply {
    let list: Vec<(&str, &str, Value)> = list
        .iter()
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.clone()))
        .collect();
    calls(&list)
}

fn bash(command: &str) -> MockReply {
    MockReply::tool("c1", "bash", json!({"command": command}))
}

fn text(t: &str) -> Step {
    Step::Reply(MockReply::text(t))
}

/// Run the turn `text` starts. `on` sees each event as it comes (and `None` every 20 ms),
/// with the events so far, and gives the ops to send.
async fn drive(
    handle: &EngineHandle,
    rx: &mut mpsc::UnboundedReceiver<Event>,
    text: &str,
    mut on: impl FnMut(Option<&Event>, &[Event]) -> Vec<Op>,
) -> Vec<Event> {
    handle.send(Op::user(text));
    let mut seen: Vec<Event> = Vec::new();
    tokio::time::timeout(PATIENCE, async {
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            tokio::select! {
                e = rx.recv() => {
                    let e = e.expect("the engine stopped");
                    let done = matches!(e, Event::TurnFinished { .. });
                    seen.push(e);
                    let ops = on(seen.last(), &seen);
                    for op in ops {
                        handle.send(op);
                    }
                    if done {
                        return;
                    }
                }
                _ = tick.tick() => {
                    for op in on(None, &seen) {
                        handle.send(op);
                    }
                }
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the turn did not end: {seen:#?}"));
    seen
}

/// The result the model got for `call` in its request `i`: its handle line, the rest, and
/// whether it is an error.
fn result_of(mock: &MockProvider, i: usize, call: &str) -> (String, String, bool) {
    let reqs = mock.requests.lock().unwrap();
    reqs[i]
        .messages
        .iter()
        .flat_map(|m| m.content.iter())
        .find_map(|b| match b {
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } if tool_use_id == call => {
                let text = low_types::result_text(content);
                let (handle, rest) = low_types::Handle::strip(&text);
                Some((
                    handle.map(|h| h.to_string()).unwrap_or_default(),
                    rest.to_string(),
                    *is_error,
                ))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no result for {call} in request {i}"))
}

/// The ids of the results of the last user message of request `i`, in order.
fn result_order(mock: &MockProvider, i: usize) -> Vec<String> {
    let reqs = mock.requests.lock().unwrap();
    let last = reqs[i].messages.last().unwrap();
    last.content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::ToolResult { tool_use_id, .. } => Some(tool_use_id.clone()),
            _ => None,
        })
        .collect()
}

fn finished_order(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ToolFinished { call, .. } => Some(call.clone()),
            _ => None,
        })
        .collect()
}

fn summary_of(events: &[Event], call: &str) -> ToolSummary {
    events
        .iter()
        .find_map(|e| match e {
            Event::ToolFinished { call: c, summary } if c == call => Some(summary.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{call} did not finish"))
}

/// Every node told for `call`, in order.
fn nodes_of(events: &[Event], call: &str) -> Vec<AgentNode> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Agent(n) if n.call == call => Some(n.clone()),
            _ => None,
        })
        .collect()
}

fn last_node(events: &[Event], call: &str) -> AgentNode {
    nodes_of(events, call)
        .pop()
        .unwrap_or_else(|| panic!("no node for {call}"))
}

fn position(events: &[Event], f: impl Fn(&Event) -> bool) -> usize {
    events.iter().position(f).expect("the event is there")
}

fn notices(events: &[Event], with: &str) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Notice { text, .. } if text.contains(with) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn requests(events: &[Event]) -> Vec<ApprovalRequest> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ApprovalRequested(r) => Some(r.clone()),
            _ => None,
        })
        .collect()
}

fn decided(events: &[Event], request: low_types::RequestId) -> Option<bool> {
    events.iter().find_map(|e| match e {
        Event::ApprovalDecided {
            request: r,
            allowed,
            ..
        } if *r == request => Some(*allowed),
        _ => None,
    })
}

fn reason(events: &[Event]) -> StopReason {
    match events.last() {
        Some(Event::TurnFinished { reason, .. }) => reason.clone(),
        other => panic!("no turn end: {other:?}"),
    }
}

fn agents_dir(cfg_paths: &Paths, cwd: &Path, session: &low_types::SessionId) -> PathBuf {
    cfg_paths
        .sessions_dir()
        .join(project_key(cwd))
        .join(&session.0)
        .join("agents")
}

fn locks_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "lock"))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn several_tasks_in_one_answer_run_at_once_and_their_results_come_back_in_call_order() {
    let dir = tmp("three");
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "One", "Job one: report."),
            task("t2", "Two", "Job two: report."),
            task("t3", "Three", "Job three: report."),
        ]),
        MockReply::text("All three reported."),
    ]));
    let late = |ms: u64, t: &str| {
        Scripted::new([Step::After(Duration::from_millis(ms), MockReply::text(t))])
    };
    let model = by_task(
        parent.clone(),
        vec![
            ("Job one", late(100, "Report one.")),
            ("Job two", late(600, "Report two.")),
            ("Job three", late(300, "Report three.")),
        ],
    );
    let handle = spawn(config(model.clone(), &dir, true));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Look at three things", |_, _| Vec::new()).await;

    assert_eq!(model.seen.most(), 3, "all three at once");
    assert_eq!(
        finished_order(&events),
        ["t1", "t3", "t2"],
        "the second last"
    );
    assert_eq!(result_order(&parent, 1), ["t1", "t2", "t3"]);
    for (i, (call, report)) in [
        ("t1", "Report one."),
        ("t2", "Report two."),
        ("t3", "Report three."),
    ]
    .into_iter()
    .enumerate()
    {
        let (handle, text, is_error) = result_of(&parent, 1, call);
        assert_eq!(handle, format!("#1.{}", i + 1));
        assert_eq!(text, report);
        assert!(!is_error);
        let node = last_node(&events, call);
        assert_eq!(node.status, AgentStatus::Done);
        assert_eq!(node.steps, 1);
        assert!(node.started_ms.is_some() && node.ended_ms.is_some());
        assert!(node.log.as_deref().is_some_and(|l| l.ends_with(".jsonl")));
    }
    assert_eq!(reason(&events), StopReason::EndTurn);
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn more_tasks_than_the_limit_queue_and_start_in_call_order() {
    let dir = tmp("queue");
    let ids = ["t1", "t2", "t3", "t4"];
    let parent = Arc::new(MockProvider::new([
        answer(
            &ids.iter()
                .map(|id| task(id, id, &format!("Job {id}: report.")))
                .collect::<Vec<_>>(),
        ),
        MockReply::text("Done."),
    ]));
    let routes: Vec<(String, Arc<dyn Provider>)> = ids
        .iter()
        .map(|id| {
            let p: Arc<dyn Provider> = Scripted::new([Step::After(
                Duration::from_millis(150),
                MockReply::text(format!("Report {id}.")),
            )]);
            (format!("Job {id}"), p)
        })
        .collect();
    let model = by_task(
        parent.clone(),
        routes
            .iter()
            .map(|(n, p)| (n.as_str(), p.clone()))
            .collect(),
    );
    let mut cfg = config(model.clone(), &dir, true);
    cfg.config.agents.parallel = 2;
    let handle = spawn(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Four things", |_, _| Vec::new()).await;

    assert_eq!(model.seen.most(), 2, "never more than the limit");
    // The first two ask before the last two (each pair at once, in either order).
    let mut order = model.seen.order();
    order[..2].sort();
    order[2..].sort();
    assert_eq!(order, ["Job t1", "Job t2", "Job t3", "Job t4"]);
    // Each is told queued first; they start in call order.
    let mut running = Vec::new();
    for e in &events {
        if let Event::Agent(n) = e
            && n.status == AgentStatus::Running
            && !running.contains(&n.call)
        {
            running.push(n.call.clone());
        }
    }
    assert_eq!(running, ids);
    for id in ids {
        assert_eq!(nodes_of(&events, id)[0].status, AgentStatus::Queued, "{id}");
        assert_eq!(last_node(&events, id).status, AgentStatus::Done, "{id}");
    }
    // The third starts once one of the first two ended.
    let third = position(
        &events,
        |e| matches!(e, Event::Agent(n) if n.call == "t3" && n.status == AgentStatus::Running),
    );
    let first_end = position(&events, |e| matches!(e, Event::ToolFinished { .. }));
    assert!(first_end < third);
    assert_eq!(result_order(&parent, 1), ids);
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tasks_apart_run_as_two_batches_in_order() {
    let dir = tmp("apart");
    let parent = Arc::new(MockProvider::new([
        calls(&[
            (
                "t1",
                "task",
                json!({"description": "A", "prompt": "Job a."}),
            ),
            (
                "t2",
                "task",
                json!({"description": "B", "prompt": "Job b."}),
            ),
            ("b1", "bash", json!({"command": "echo between"})),
            (
                "t3",
                "task",
                json!({"description": "C", "prompt": "Job c."}),
            ),
        ]),
        MockReply::text("Done."),
    ]));
    let model = by_task(
        parent.clone(),
        vec![
            ("Job a", Scripted::new([text("A.")])),
            ("Job b", Scripted::new([text("B.")])),
            ("Job c", Scripted::new([text("C.")])),
        ],
    );
    let handle = spawn(config(model, &dir, true));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Go", |_, _| Vec::new()).await;
    let end = |id: &str| {
        position(
            &events,
            |e| matches!(e, Event::ToolFinished { call, .. } if call == id),
        )
    };
    let start = |id: &str| {
        position(
            &events,
            |e| matches!(e, Event::ToolStarted { call, .. } if call == id),
        )
    };
    assert!(end("t1") < start("b1") && end("t2") < start("b1"));
    assert!(end("b1") < start("t3"));
    assert_eq!(result_order(&parent, 1), ["t1", "t2", "b1", "t3"]);
    assert_eq!(result_of(&parent, 1, "t3").1, "C.");
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_twenty_fifth_task_in_one_answer_is_not_started() {
    let dir = tmp("twenty-five");
    let list: Vec<_> = (1..=25)
        .map(|i| task(&format!("t{i}"), "Item", &format!("Find item {i:02}.")))
        .collect();
    let parent = Arc::new(MockProvider::new([answer(&list), MockReply::text("Done.")]));
    let items = Arc::new(MockProvider::new([]));
    for i in 1..=24 {
        items.push_for(
            format!("Find item {i:02}"),
            MockReply::text(format!("Item {i}.")),
        );
    }
    let model = by_task(parent.clone(), vec![("Find item", items.clone())]);
    let handle = spawn(config(model, &dir, true));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Find them all", |_, _| Vec::new()).await;

    assert_eq!(items.request_count(), 24);
    let (h, result, is_error) = result_of(&parent, 1, "t25");
    assert_eq!(h, "#1.25");
    assert_eq!(
        result,
        "This sub-agent was not started: one step starts at most 24."
    );
    assert!(is_error);
    assert_eq!(result_of(&parent, 1, "t24").1, "Item 24.");
    assert_eq!(
        notices(&events, "sub-agents start from one step"),
        ["Only 24 sub-agents start from one step; 1 was not started."]
    );
    let node = last_node(&events, "t25");
    assert_eq!(node.status, AgentStatus::Stopped);
    assert_eq!(node.limit, Some(AgentLimit::TooMany(24)));
    assert_eq!(node.started_ms, None);
    handle.send(Op::Shutdown);
}

/// One step with 24 `task` calls, each answering after `ms`, on `[agents] parallel`
/// `parallel`; the first one is refused for rate once when `refuse_first`. The parent's
/// mock, the router (which counts how many ask at once) and the turn's events.
async fn twenty_four(
    name: &str,
    parallel: u32,
    ms: u64,
    refuse_first: bool,
) -> (Arc<MockProvider>, Arc<support::ByTask>, Vec<Event>) {
    let dir = tmp(name);
    let ids: Vec<String> = (1..=24).map(|i| format!("t{i:02}")).collect();
    let parent = Arc::new(MockProvider::new([
        answer(
            &ids.iter()
                .map(|id| task(id, id, &format!("Job {id}: report.")))
                .collect::<Vec<_>>(),
        ),
        MockReply::text("Done."),
    ]));
    let routes: Vec<(String, Arc<dyn Provider>)> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let reply = Step::After(
                Duration::from_millis(ms),
                MockReply::text(format!("Report {id}.")),
            );
            let p: Arc<dyn Provider> = if i == 0 && refuse_first {
                Scripted::new([
                    Step::Fail(ProviderError::Http {
                        status: 429,
                        body: "rate_limit_error: slow down".into(),
                        retry_after: Some(1),
                    }),
                    reply,
                ])
            } else {
                Scripted::new([reply])
            };
            (format!("Job {id}"), p)
        })
        .collect();
    let model = by_task(
        parent.clone(),
        routes
            .iter()
            .map(|(n, p)| (n.as_str(), p.clone()))
            .collect(),
    );
    let mut cfg = config(model.clone(), &dir, true);
    cfg.config.agents.parallel = parallel;
    let handle = spawn(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Twenty-four jobs", |_, _| Vec::new()).await;
    handle.send(Op::Shutdown);
    for id in &ids {
        assert_eq!(
            result_of(&parent, 1, id).1,
            format!("Report {id}."),
            "every one reported"
        );
    }
    (parent, model, events)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn twenty_four_sub_agents_run_at_the_same_moment_on_a_limit_of_twenty_four() {
    let (_parent, model, events) = twenty_four("all-24", 24, 1500, false).await;
    assert_eq!(model.seen.most(), 24, "all twenty-four at once");
    // Every one was running before the first one ended.
    let first_end = position(&events, |e| matches!(e, Event::ToolFinished { .. }));
    let running = events[..first_end]
        .iter()
        .filter_map(|e| match e {
            Event::Agent(n) if n.status == AgentStatus::Running => Some(n.call.clone()),
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(running.len(), 24);
    assert!(notices(&events, "sub-agents start from one step").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lower_limit_runs_only_that_many_of_twenty_four_at_once() {
    let (_parent, model, _events) = twenty_four("five-of-24", 5, 150, false).await;
    assert_eq!(model.seen.most(), 5, "never more than the limit");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rate_limit_halves_a_limit_of_twenty_four() {
    let (_parent, _model, events) = twenty_four("rate-24", 24, 300, true).await;
    assert_eq!(
        notices(&events, "limiting requests"),
        [
            "The provider is limiting requests. Sub-agents now run 12 at a time and wait before they retry."
        ]
    );
}

/// Two sub-agents that each run a command that needs an answer.
fn two_asking(
    dir: &Path,
    first: &str,
    second: &str,
) -> (Arc<MockProvider>, Arc<support::ByTask>, EngineHandle) {
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "Make one", "Job one: make it."),
            task("t2", "Make two", "Job two: make it."),
        ]),
        MockReply::text("Both done."),
    ]));
    let model = by_task(
        parent.clone(),
        vec![
            (
                "Job one",
                Scripted::new([Step::Reply(bash(first)), text("Made one.")]),
            ),
            (
                "Job two",
                Scripted::new([Step::Reply(bash(second)), text("Made two.")]),
            ),
        ],
    );
    let handle = spawn(config(model.clone(), dir, false));
    (parent, model, handle)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn approvals_from_two_sub_agents_queue_and_each_names_its_sub_agent() {
    let dir = tmp("two-ask");
    let (parent, _model, handle) = two_asking(&dir, "touch one.txt", "touch two.txt");
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut answered = Vec::new();
    let events = drive(&handle, &mut rx, "Make both", |_, seen| {
        let asked = requests(seen);
        let of = |call: &str| asked.iter().find(|r| r.call.id == call).map(|r| r.id);
        let mut ops = Vec::new();
        // The second first; the first only once the second's sub-agent went on to its end.
        if let (Some(_), Some(two)) = (of("t1"), of("t2"))
            && !answered.contains(&two)
        {
            answered.push(two);
            ops.push(Op::Approval {
                request: two,
                decision: Decision::AllowOnce,
            });
        }
        let two_done = seen
            .iter()
            .any(|e| matches!(e, Event::ToolFinished { call, .. } if call == "t2"));
        if let Some(one) = of("t1")
            && two_done
            && !answered.contains(&one)
        {
            answered.push(one);
            ops.push(Op::Approval {
                request: one,
                decision: Decision::AllowOnce,
            });
        }
        ops
    })
    .await;
    let asked = requests(&events);
    assert_eq!(asked.len(), 2);
    let one = asked.iter().find(|r| r.call.id == "t1").unwrap();
    let two = asked.iter().find(|r| r.call.id == "t2").unwrap();
    assert_ne!(one.id, two.id);
    assert_eq!(one.agent.as_deref(), Some("Make one"));
    assert_eq!(two.agent.as_deref(), Some("Make two"));
    assert_eq!(one.title, "bash touch one.txt");
    // While the first waited its node said so, with its request.
    assert!(
        nodes_of(&events, "t1")
            .iter()
            .any(|n| n.status == AgentStatus::Waiting && n.pending == [one.id])
    );
    let two_end = position(
        &events,
        |e| matches!(e, Event::ToolFinished { call, .. } if call == "t2"),
    );
    let one_answered = position(
        &events,
        |e| matches!(e, Event::ApprovalDecided { request, .. } if *request == one.id),
    );
    assert!(two_end < one_answered, "the second went on alone");
    // The commands are sh's: cmd on Windows has no `touch`.
    if cfg!(unix) {
        assert!(dir.join("one.txt").is_file() && dir.join("two.txt").is_file());
    }
    assert_eq!(result_of(&parent, 1, "t1").1, "Made one.");
    assert_eq!(result_of(&parent, 1, "t2").1, "Made two.");
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn allowing_for_the_session_answers_the_other_sub_agents_request_too() {
    let dir = tmp("for-session");
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "Make it", "Job one: make it."),
            task("t2", "Again", "Job two: make it again."),
        ]),
        answer(&[task("t3", "Third", "Job three: and again.")]),
        MockReply::text("All made."),
    ]));
    // Two commands of one pattern: the same request would be asked once anyway.
    let make =
        |f: &str, t: &str| Scripted::new([Step::Reply(bash(&format!("touch -c {f}"))), text(t)]);
    let model = by_task(
        parent.clone(),
        vec![
            ("Job one", make("made.txt", "Made it.")),
            ("Job two", make("again.txt", "Made it again.")),
            ("Job three", make("third.txt", "Made it a third time.")),
        ],
    );
    let handle = spawn(config(model, &dir, false));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut sent = None;
    let events = drive(&handle, &mut rx, "Make it", |_, seen| {
        let asked = requests(seen);
        if asked.len() == 2 && sent.is_none() {
            sent = Some(asked[0].id);
            return vec![Op::Approval {
                request: asked[0].id,
                decision: Decision::AllowSession,
            }];
        }
        Vec::new()
    })
    .await;
    let asked = requests(&events);
    assert_eq!(asked.len(), 2, "the third asked nothing: {asked:?}");
    let other = asked.iter().find(|r| Some(r.id) != sent).unwrap();
    assert_eq!(
        decided(&events, other.id),
        Some(true),
        "answered by the rule"
    );
    assert_eq!(result_of(&parent, 1, "t1").1, "Made it.");
    assert_eq!(result_of(&parent, 1, "t2").1, "Made it again.");
    assert_eq!(result_of(&parent, 2, "t3").1, "Made it a third time.");
    assert!(handle.attach().await.unwrap().0.pending.is_empty());
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mode_change_during_a_batch_settles_what_it_allows() {
    let dir = tmp("mode");
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "One", "Job one: make it."),
            task("t2", "Two", "Job two: make it."),
        ]),
        MockReply::text("Both."),
    ]));
    let model = by_task(
        parent.clone(),
        vec![
            (
                "Job one",
                Scripted::new([Step::Reply(bash("touch one.txt")), text("One.")]),
            ),
            (
                "Job two",
                Scripted::new([Step::Reply(bash("touch two.txt")), text("Two.")]),
            ),
        ],
    );
    let mut cfg = config(model, &dir, false);
    cfg.auto_allowed = true;
    cfg.auto_basis = AutoBasis::Flag;
    let handle = spawn(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut changed = false;
    let events = drive(&handle, &mut rx, "Make both", |_, seen| {
        if requests(seen).len() == 2 && !changed {
            changed = true;
            return vec![Op::SetMode {
                mode: PermissionMode::Auto,
            }];
        }
        Vec::new()
    })
    .await;
    for r in requests(&events) {
        assert_eq!(decided(&events, r.id), Some(true), "{}", r.title);
    }
    assert_eq!(result_of(&parent, 1, "t1").1, "One.");
    assert_eq!(result_of(&parent, 1, "t2").1, "Two.");
    // The commands are sh's: cmd on Windows has no `touch`.
    if cfg!(unix) {
        assert!(dir.join("one.txt").is_file() && dir.join("two.txt").is_file());
    }
    handle.send(Op::Shutdown);
}

/// Both sub-agents wait on a request: their nodes say so.
fn both_waiting(seen: &[Event]) -> bool {
    ["t1", "t2"].iter().all(|c| {
        nodes_of(seen, c)
            .pop()
            .is_some_and(|n| n.status == AgentStatus::Waiting && !n.pending.is_empty())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_request_from_two_sub_agents_is_asked_once() {
    let dir = tmp("same");
    let (parent, _model, handle) = two_asking(&dir, "cat /etc/hosts", "cat /etc/hosts");
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut answered = false;
    let events = drive(&handle, &mut rx, "Read it twice", |_, seen| {
        let asked = requests(seen);
        if answered || asked.is_empty() || !both_waiting(seen) {
            return Vec::new();
        }
        answered = true;
        // Once: it lets both through, and grants nothing.
        vec![Op::Approval {
            request: asked[0].id,
            decision: Decision::AllowOnce,
        }]
    })
    .await;
    let asked = requests(&events);
    assert_eq!(asked.len(), 1, "asked once for both: {asked:#?}");
    assert_eq!(decided(&events, asked[0].id), Some(true));
    let told = events
        .iter()
        .filter(|e| matches!(e, Event::ApprovalDecided { .. }))
        .count();
    assert_eq!(told, 1, "decided once");
    assert_eq!(result_of(&parent, 1, "t1").1, "Made one.");
    assert_eq!(result_of(&parent, 1, "t2").1, "Made two.");
    assert!(last_node(&events, "t1").pending.is_empty());
    assert!(last_node(&events, "t2").pending.is_empty());
    assert!(handle.attach().await.unwrap().0.pending.is_empty());
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_denial_of_the_same_request_reaches_both_sub_agents() {
    let dir = tmp("same-deny");
    let (parent, _model, handle) = two_asking(&dir, "touch same.txt", "touch same.txt");
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut answered = false;
    let events = drive(&handle, &mut rx, "Make it twice", |_, seen| {
        let asked = requests(seen);
        if answered || asked.is_empty() || !both_waiting(seen) {
            return Vec::new();
        }
        answered = true;
        vec![Op::Approval {
            request: asked[0].id,
            decision: Decision::Deny { feedback: None },
        }]
    })
    .await;
    assert_eq!(requests(&events).len(), 1);
    assert_eq!(result_of(&parent, 1, "t1").1, "Made one.");
    assert_eq!(result_of(&parent, 1, "t2").1, "Made two.");
    assert!(!dir.join("same.txt").exists(), "denied for both");
    handle.send(Op::Shutdown);
}

/// "Once" lets the request through once: the same request from a sub-agent that asks
/// after the answer is asked again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_request_after_an_answer_once_is_asked_again() {
    let dir = tmp("same-later");
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "Make one", "Job one: make it."),
            task("t2", "Make two", "Job two: make it."),
        ]),
        MockReply::text("Both done."),
    ]));
    let second = Scripted::new([
        Step::After(Duration::from_millis(400), bash("cat /etc/hosts")),
        text("Made two."),
    ]);
    let model = by_task(
        parent.clone(),
        vec![
            (
                "Job one",
                Scripted::new([Step::Reply(bash("cat /etc/hosts")), text("Made one.")]),
            ),
            ("Job two", second),
        ],
    );
    let handle = spawn(config(model, &dir, false));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut answered: Vec<low_types::RequestId> = Vec::new();
    let events = drive(&handle, &mut rx, "Read it twice", |_, seen| {
        let mut ops = Vec::new();
        for r in requests(seen) {
            if !answered.contains(&r.id) {
                answered.push(r.id);
                ops.push(Op::Approval {
                    request: r.id,
                    decision: Decision::AllowOnce,
                });
            }
        }
        ops
    })
    .await;
    assert_eq!(requests(&events).len(), 2, "asked again after once");
    assert_eq!(result_of(&parent, 1, "t1").1, "Made one.");
    assert_eq!(result_of(&parent, 1, "t2").1, "Made two.");
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_agent_stops_one_and_the_others_and_the_turn_go_on() {
    let dir = tmp("stop-one");
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "Wait", "Job one: think forever."),
            task("t2", "Report", "Job two: report."),
        ]),
        MockReply::text("One was stopped."),
    ]));
    let hang = Scripted::new([Step::Hang]);
    let model = by_task(
        parent.clone(),
        vec![
            ("Job one", hang.clone()),
            (
                "Job two",
                Scripted::new([Step::After(
                    Duration::from_millis(200),
                    MockReply::text("Report two."),
                )]),
            ),
        ],
    );
    let cfg = config(model, &dir, true);
    let paths = cfg.paths.clone();
    let handle = spawn(cfg);
    let (snap, mut rx) = handle.attach().await.unwrap();
    let mut stopped = false;
    let events = drive(&handle, &mut rx, "Two jobs", |_, _| {
        if !stopped && hang.waiting() == 1 {
            stopped = true;
            return vec![Op::StopAgent { call: "t1".into() }];
        }
        Vec::new()
    })
    .await;
    assert_eq!(reason(&events), StopReason::EndTurn, "the turn went on");
    let (_, result, is_error) = result_of(&parent, 1, "t1");
    assert!(
        result.ends_with("[stopped by the user: do not start it again unless asked]"),
        "{result}"
    );
    assert!(is_error);
    assert_eq!(summary_of(&events, "t1").detail.as_deref(), Some("stopped"));
    assert_eq!(result_of(&parent, 1, "t2").1, "Report two.");
    let node = last_node(&events, "t1");
    assert_eq!(
        (node.status, node.limit),
        (AgentStatus::Stopped, Some(AgentLimit::User))
    );
    assert_eq!(hang.waiting(), 0, "its request was stopped");
    assert!(locks_in(&agents_dir(&paths, &dir, &snap.session.id)).is_empty());
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_a_queued_sub_agent_never_starts_it() {
    let dir = tmp("stop-queued");
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "First", "Job one: report."),
            task("t2", "Second", "Job two: report."),
        ]),
        MockReply::text("Done."),
    ]));
    let second = Scripted::new([text("Report two.")]);
    let model = by_task(
        parent.clone(),
        vec![
            (
                "Job one",
                Scripted::new([Step::After(
                    Duration::from_millis(300),
                    MockReply::text("Report one."),
                )]),
            ),
            ("Job two", second.clone()),
        ],
    );
    let mut cfg = config(model, &dir, true);
    cfg.config.agents.parallel = 1;
    let handle = spawn(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut stopped = false;
    let events = drive(&handle, &mut rx, "Two jobs", |e, _| {
        if !stopped
            && let Some(Event::Agent(n)) = e
            && n.call == "t1"
            && n.status == AgentStatus::Running
        {
            stopped = true;
            return vec![Op::StopAgent { call: "t2".into() }];
        }
        Vec::new()
    })
    .await;
    assert_eq!(second.asked(), 0, "it never asked anything");
    let (_, result, is_error) = result_of(&parent, 1, "t2");
    assert_eq!(
        result,
        "This sub-agent was not started: the user stopped it. Do not start it again unless asked."
    );
    assert!(is_error);
    let node = last_node(&events, "t2");
    assert_eq!(
        (node.status, node.limit, node.started_ms),
        (AgentStatus::Stopped, Some(AgentLimit::User), None)
    );
    assert_eq!(result_of(&parent, 1, "t1").1, "Report one.");
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_ends_a_retry_wait_at_once() {
    let dir = tmp("stop-retry");
    let parent = Arc::new(MockProvider::new([
        answer(&[task("t1", "Busy", "Job one: report.")]),
        MockReply::text("Stopped it."),
    ]));
    let limited = Scripted::new([
        Step::Fail(ProviderError::Http {
            status: 429,
            body: "rate_limit_error: slow down".into(),
            retry_after: Some(30),
        }),
        text("Too late."),
    ]);
    let model = by_task(parent.clone(), vec![("Job one", limited.clone())]);
    let handle = spawn(config(model, &dir, true));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let started = std::time::Instant::now();
    let mut stopped = false;
    let events = drive(&handle, &mut rx, "One job", |e, _| {
        if !stopped
            && let Some(Event::Agent(n)) = e
            && n.phase == Some(AgentPhase::Retry)
        {
            stopped = true;
            return vec![Op::StopAgent { call: "t1".into() }];
        }
        Vec::new()
    })
    .await;
    assert!(stopped, "its node said it waits to retry");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the wait ended"
    );
    assert_eq!(limited.asked(), 1, "it never asked again");
    let retrying = nodes_of(&events, "t1")
        .into_iter()
        .find(|n| n.phase == Some(AgentPhase::Retry))
        .unwrap();
    assert!(retrying.retry_at_ms.is_some());
    assert!(
        result_of(&parent, 1, "t1")
            .1
            .ends_with("[stopped by the user: do not start it again unless asked]")
    );
    // A batch of one never halves: nothing is said about the provider's limit.
    assert!(notices(&events, "limiting requests").is_empty());
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_interrupt_stops_every_sub_agent_within_one_grace() {
    let dir = tmp("interrupt");
    let parent = Arc::new(MockProvider::new([answer(&[
        task("t1", "One", "Job one: think."),
        task("t2", "Two", "Job two: think."),
        task("t3", "Three", "Job three: think."),
    ])]));
    let hang = Scripted::new([Step::Hang, Step::Hang, Step::Hang]);
    let model = by_task(
        parent.clone(),
        vec![
            ("Job one", hang.clone()),
            ("Job two", hang.clone()),
            ("Job three", hang.clone()),
        ],
    );
    let handle = spawn(config(model, &dir, true));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let started = std::time::Instant::now();
    let mut sent = false;
    let events = drive(&handle, &mut rx, "Think", |_, _| {
        if !sent && hang.waiting() == 3 {
            sent = true;
            return vec![Op::Interrupt];
        }
        Vec::new()
    })
    .await;
    assert!(started.elapsed() < Duration::from_secs(8));
    assert_eq!(reason(&events), StopReason::Interrupted);
    for id in ["t1", "t2", "t3"] {
        let s = summary_of(&events, id);
        assert!(!s.ok);
        assert_eq!(s.detail.as_deref(), Some("interrupted"), "{id}");
        assert_eq!(last_node(&events, id).limit, Some(AgentLimit::Turn));
    }
    assert_eq!(hang.waiting(), 0);
    assert_eq!(parent.request_count(), 1, "the turn stopped too");
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shutdown_during_a_batch_leaves_no_child() {
    let dir = tmp("shutdown");
    let parent = Arc::new(MockProvider::new([answer(&[
        task("t1", "One", "Job one: think."),
        task("t2", "Two", "Job two: think."),
        task("t3", "Three", "Job three: think."),
    ])]));
    let hang = Scripted::new([Step::Hang, Step::Hang, Step::Hang]);
    let model = by_task(
        parent,
        vec![
            ("Job one", hang.clone()),
            ("Job two", hang.clone()),
            ("Job three", hang.clone()),
        ],
    );
    let cfg = config(model, &dir, true);
    let paths = cfg.paths.clone();
    let handle = spawn(cfg);
    let (snap, _rx) = handle.attach().await.unwrap();
    handle.send(Op::user("Think"));
    let until = std::time::Instant::now() + PATIENCE;
    while hang.waiting() < 3 {
        assert!(std::time::Instant::now() < until, "they never all asked");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    handle.send(Op::Shutdown);
    tokio::time::timeout(Duration::from_secs(10), handle.closed())
        .await
        .expect("the parent stopped");
    assert_eq!(hang.waiting(), 0);
    let agents = agents_dir(&paths, &dir, &snap.session.id);
    assert!(locks_in(&agents).is_empty(), "no child engine is left");
}

/// A turn whose two sub-agents (one at a time) meet a turn limit, then a third `task`.
async fn turn_limit(
    tag: &str,
    set: impl FnOnce(&mut low_core::config::AgentsConfig),
    first: Arc<Scripted>,
) -> (Vec<Event>, Arc<MockProvider>, Arc<Scripted>) {
    let dir = tmp(tag);
    std::fs::write(dir.join("a.txt"), "alpha\n").unwrap();
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "First", "Job one: read."),
            task("t2", "Second", "Job two: read."),
        ]),
        answer(&[task("t3", "Third", "Job three: read.")]),
        MockReply::text("Done with what there is."),
    ]));
    let second = Scripted::new([text("Two.")]);
    let model = by_task(
        parent.clone(),
        vec![
            ("Job one", first),
            ("Job two", second.clone()),
            ("Job three", second.clone()),
        ],
    );
    let mut cfg = config(model, &dir, true);
    cfg.config.agents.parallel = 1;
    set(&mut cfg.config.agents);
    let handle = spawn(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Read", |_, _| Vec::new()).await;
    handle.send(Op::Shutdown);
    (events, parent, second)
}

fn reads(n: usize) -> Vec<Step> {
    (0..n)
        .map(|i| {
            Step::After(
                Duration::from_millis(30),
                MockReply::tool(&format!("r{i}"), "read", json!({"path": "a.txt"})),
            )
        })
        .collect()
}

/// A turn limit: its name, how it is set, the first sub-agent's model, the limit as the
/// results say it, and the notice's words.
type Case = (
    &'static str,
    Box<dyn FnOnce(&mut low_core::config::AgentsConfig)>,
    Arc<Scripted>,
    &'static str,
    &'static str,
);

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_turn_limit_stops_the_running_ones_and_does_not_start_the_queued() {
    let cases: [Case; 3] = [
        (
            "limit-tokens",
            Box::new(|a| a.turn_max_tokens = 1),
            Scripted::new(reads(5)),
            "token limit of 1",
            "this turn reached its limit of 1 input tokens for sub-agents",
        ),
        (
            "limit-time",
            Box::new(|a| a.turn_timeout_secs = 1),
            Scripted::new([Step::Hang]),
            "time limit of 1 s",
            "this turn reached its limit of 1 s for sub-agents",
        ),
        (
            "limit-cost",
            Box::new(|a| a.turn_max_cost_usd = 0.000_001),
            Scripted::new(reads(5)),
            "cost limit of $0.00",
            "this turn reached its limit of $0.00 for sub-agents",
        ),
    ];
    for (tag, set, first, limit, notice) in cases {
        let started = std::time::Instant::now();
        let (events, parent, second) = turn_limit(tag, set, first).await;
        assert!(started.elapsed() < Duration::from_secs(10), "{tag}");
        let (_, one, _) = result_of(&parent, 1, "t1");
        assert!(
            one.ends_with(&format!(
                "[stopped: this turn's sub-agents reached their {limit}]"
            )),
            "{tag}: {one}"
        );
        let not_started = format!(
            "This sub-agent was not started: this turn's sub-agents reached their {limit}."
        );
        assert_eq!(result_of(&parent, 1, "t2").1, not_started, "{tag}");
        assert_eq!(
            result_of(&parent, 2, "t3").1,
            not_started,
            "{tag}: refused later"
        );
        assert_eq!(second.asked(), 0, "{tag}: neither started");
        let said = notices(&events, "Sub-agents stopped");
        assert_eq!(said.len(), 1, "{tag}: {said:?}");
        assert!(said[0].contains(notice), "{tag}: {}", said[0]);
        assert!(said[0].ends_with("Change it in Settings › Advanced › Sub-agents."));
        assert_eq!(
            reason(&events),
            StopReason::EndTurn,
            "{tag}: the turn goes on"
        );
        assert_eq!(last_node(&events, "t1").status, AgentStatus::Stopped);
        assert_eq!(last_node(&events, "t2").started_ms, None);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_turns_time_does_not_run_while_every_sub_agent_waits_for_the_user() {
    let dir = tmp("limit-wait");
    let parent = Arc::new(MockProvider::new([
        answer(&[task("t1", "Make", "Job one: make it.")]),
        MockReply::text("Made."),
    ]));
    let model = by_task(
        parent.clone(),
        vec![(
            "Job one",
            Scripted::new([Step::Reply(bash("touch made.txt")), text("Made it.")]),
        )],
    );
    let mut cfg = config(model, &dir, false);
    cfg.config.agents.turn_timeout_secs = 1;
    let handle = spawn(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut asked_at = None;
    let mut answered = false;
    let events = drive(&handle, &mut rx, "Make it", |e, seen| {
        if let Some(Event::ApprovalRequested(_)) = e {
            asked_at = Some(std::time::Instant::now());
        }
        if let Some(at) = asked_at
            && !answered
            && at.elapsed() > Duration::from_millis(1500)
        {
            answered = true;
            return vec![Op::Approval {
                request: requests(seen)[0].id,
                decision: Decision::AllowOnce,
            }];
        }
        Vec::new()
    })
    .await;
    assert!(answered);
    assert_eq!(result_of(&parent, 1, "t1").1, "Made it.", "not stopped");
    assert!(notices(&events, "Sub-agents stopped").is_empty());
    let node = last_node(&events, "t1");
    assert_eq!(node.status, AgentStatus::Done);
    assert!(node.waited_ms >= 1000, "{}", node.waited_ms);
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rate_limit_holds_every_sub_agent_back_and_halves_the_limit() {
    let dir = tmp("rate");
    let ids = ["t1", "t2", "t3", "t4", "t5"];
    let parent = Arc::new(MockProvider::new([
        answer(
            &ids.iter()
                .map(|id| task(id, id, &format!("Job {id}: report.")))
                .collect::<Vec<_>>(),
        ),
        MockReply::text("Done."),
    ]));
    let limited = Scripted::new([
        Step::Fail(ProviderError::Http {
            status: 429,
            body: "rate_limit_error: slow down".into(),
            retry_after: Some(1),
        }),
        text("Report t1."),
    ]);
    let mut routes: Vec<(String, Arc<dyn Provider>)> =
        vec![("Job t1".into(), limited.clone() as Arc<dyn Provider>)];
    for id in &ids[1..] {
        routes.push((
            format!("Job {id}"),
            Scripted::new([Step::After(
                Duration::from_millis(300),
                MockReply::text(format!("Report {id}.")),
            )]),
        ));
    }
    let model = by_task(
        parent.clone(),
        routes
            .iter()
            .map(|(n, p)| (n.as_str(), p.clone()))
            .collect(),
    );
    let mut cfg = config(model.clone(), &dir, true);
    cfg.config.agents.parallel = 4;
    let handle = spawn(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Five jobs", |_, _| Vec::new()).await;

    // One notice; the refused one's node waited to retry.
    assert_eq!(
        notices(&events, "limiting requests"),
        [
            "The provider is limiting requests. Sub-agents now run 2 at a time and wait before they retry."
        ]
    );
    assert!(
        nodes_of(&events, "t1")
            .iter()
            .any(|n| n.phase == Some(AgentPhase::Retry) && n.retry_at_ms.is_some())
    );
    // No request started inside the wait the refusal asked for.
    let refused = limited.failed_at.lock().unwrap()[0];
    let gate = refused + Duration::from_millis(950);
    for (who, at) in model.seen.started.lock().unwrap().iter() {
        assert!(
            *at <= refused || *at >= gate,
            "{who} started {:?} after the refusal",
            *at - refused
        );
    }
    // The fifth started only once fewer than the new limit (2) ran: three had ended.
    let fifth = position(
        &events,
        |e| matches!(e, Event::Agent(n) if n.call == "t5" && n.status == AgentStatus::Running),
    );
    let ended_before = events[..fifth]
        .iter()
        .filter(|e| matches!(e, Event::ToolFinished { .. }))
        .count();
    assert!(ended_before >= 3, "{ended_before} had ended");
    for id in ids {
        assert_eq!(
            result_of(&parent, 1, id).1,
            format!("Report {id}."),
            "every one reported"
        );
    }
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_plans_usage_limit_in_one_sub_agent_ends_the_batch() {
    let dir = tmp("usage-limit");
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "One", "Job one: report."),
            task("t2", "Two", "Job two: report."),
            task("t3", "Three", "Job three: report."),
        ]),
        MockReply::text("The limit was reached."),
    ]));
    let limit = format!(
        "Usage limit reached. Try again later or see {}",
        low_types::CHATGPT_USAGE_URL
    );
    // The first fails with the plan's usage limit while the second runs.
    let failing = Scripted::new([Step::Fail(ProviderError::Other(limit.clone()))]);
    let hang = Scripted::new([Step::Hang]);
    let third = Scripted::new([text("Three.")]);
    let model = by_task(
        parent.clone(),
        vec![
            ("Job one", failing.clone()),
            ("Job two", hang.clone()),
            ("Job three", third.clone()),
        ],
    );
    let mut cfg = config(model, &dir, true);
    cfg.config.agents.parallel = 2;
    let handle = spawn(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Three jobs", |_, _| Vec::new()).await;
    let (_, one, one_error) = result_of(&parent, 1, "t1");
    assert!(
        one.contains("[the sub-agent failed: Usage limit reached."),
        "{one}"
    );
    assert!(one_error);
    assert!(
        result_of(&parent, 1, "t2")
            .1
            .ends_with("[stopped: the plan's usage limit was reached]")
    );
    assert_eq!(
        result_of(&parent, 1, "t3").1,
        "This sub-agent was not started: the plan's usage limit was reached."
    );
    assert_eq!(third.asked(), 0);
    assert_eq!(hang.waiting(), 0);
    assert_eq!(last_node(&events, "t1").status, AgentStatus::Failed);
    assert_eq!(last_node(&events, "t2").limit, Some(AgentLimit::UsageLimit));
    handle.send(Op::Shutdown);
}

// The commands are sh's (`;`, `sleep`, `ls`), and what is checked is their timing: cmd on
// Windows has none of them, so its commands would end at once, in any order.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sub_agents_commands_that_may_write_run_one_at_a_time_and_read_only_ones_together() {
    // Two commands that append to one file: one runs, then the other.
    let dir = tmp("command-turn");
    let line =
        |who: &str| format!("echo start-{who} >> log.txt; sleep 0.4; echo end-{who} >> log.txt");
    let (parent, _model, handle) = two_asking(&dir, &line("a"), &line("b"));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut answered = false;
    let events = drive(&handle, &mut rx, "Write both", |_, seen| {
        let asked = requests(seen);
        if asked.len() == 2 && !answered {
            answered = true;
            return asked
                .iter()
                .map(|r| Op::Approval {
                    request: r.id,
                    decision: Decision::AllowOnce,
                })
                .collect();
        }
        Vec::new()
    })
    .await;
    let log = std::fs::read_to_string(dir.join("log.txt")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 4, "{log}");
    let (x, y) = (&lines[0][6..], &lines[2][6..]);
    assert_ne!(x, y);
    assert_eq!(
        lines,
        [
            format!("start-{x}"),
            format!("end-{x}"),
            format!("start-{y}"),
            format!("end-{y}")
        ],
        "never interleaved"
    );
    assert!(
        ["t1", "t2"].iter().any(|id| nodes_of(&events, id)
            .iter()
            .any(|n| n.phase == Some(AgentPhase::Turn))),
        "one waited for the other's command"
    );
    assert_eq!(result_of(&parent, 1, "t1").1, "Made one.");
    handle.send(Op::Shutdown);

    // A read-only command runs while another sub-agent's command holds the turn.
    let dir = tmp("command-read");
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "Slow", "Job one: write slowly."),
            task("t2", "List", "Job two: list."),
        ]),
        MockReply::text("Both."),
    ]));
    let model = by_task(
        parent.clone(),
        vec![
            (
                "Job one",
                Scripted::new([
                    Step::Reply(bash("sleep 1; echo slow >> slow.txt")),
                    text("Wrote."),
                ]),
            ),
            (
                "Job two",
                Scripted::new([
                    Step::After(Duration::from_millis(300), bash("ls")),
                    text("Listed."),
                ]),
            ),
        ],
    );
    let handle = spawn(config(model, &dir, false));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Write and list", |e, _| match e {
        Some(Event::ApprovalRequested(r)) => vec![Op::Approval {
            request: r.id,
            decision: Decision::AllowOnce,
        }],
        _ => Vec::new(),
    })
    .await;
    let done = |call: &str| {
        position(&events, |e| {
            matches!(e, Event::AgentStep { call: c, step }
                if c == call && step.state == AgentStepState::Done)
        })
    };
    assert!(done("t2") < done("t1"), "the listing did not wait");
    assert!(
        !nodes_of(&events, "t2")
            .iter()
            .any(|n| n.phase == Some(AgentPhase::Turn))
    );
    assert_eq!(result_of(&parent, 1, "t2").1, "Listed.");
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_snapshot_taken_during_a_batch_has_its_nodes_steps_and_calls() {
    let dir = tmp("snapshot");
    std::fs::write(dir.join("a.txt"), "alpha\n").unwrap();
    let parent = Arc::new(MockProvider::new([answer(&[
        task("t1", "One", "Job one: read."),
        task("t2", "Two", "Job two: read."),
    ])]));
    let read_then_hang = || {
        Scripted::new([
            Step::Reply(MockReply::tool("r1", "read", json!({"path": "a.txt"}))),
            Step::Hang,
        ])
    };
    let (one, two) = (read_then_hang(), read_then_hang());
    let model = by_task(
        parent,
        vec![("Job one", one.clone()), ("Job two", two.clone())],
    );
    let handle = spawn(config(model, &dir, true));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("Read twice"));
    let until = std::time::Instant::now() + PATIENCE;
    while one.waiting() + two.waiting() < 2 {
        assert!(std::time::Instant::now() < until, "they never got that far");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Both models are waiting on their second step; the engine may still be counting the
    // first one's read (a slow runner): take the snapshot once it has, or at the deadline.
    let snap = loop {
        let snap = handle.attach().await.unwrap().0;
        let counted = snap.agents.len() == 2
            && snap.agents.iter().all(|a| {
                a.node.actions == 1
                    && a.steps
                        .first()
                        .is_some_and(|s| s.state == AgentStepState::Done)
            });
        if counted || std::time::Instant::now() >= until {
            break snap;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(snap.agents.len(), 2);
    for (a, call) in snap.agents.iter().zip(["t1", "t2"]) {
        assert_eq!(a.node.call, call);
        assert_eq!(a.node.status, AgentStatus::Running);
        assert_eq!(a.node.actions, 1);
        assert_eq!(a.node.step.as_deref(), Some("read a.txt"));
        assert_eq!(a.steps.len(), 1);
        assert_eq!(a.steps[0].title, "read a.txt");
        assert_eq!(a.steps[0].state, AgentStepState::Done);
    }
    let live = snap.live.expect("a turn runs");
    assert_eq!(live.tool.as_deref(), Some("t1"));
    assert_eq!(live.tools, ["t1", "t2"]);
    handle.send(Op::Interrupt);
    tokio::time::timeout(PATIENCE, async {
        while let Some(e) = rx.recv().await {
            if matches!(e, Event::TurnFinished { .. }) {
                return;
            }
        }
    })
    .await
    .expect("the turn ended");
    let after = handle.attach().await.unwrap().0;
    assert!(after.agents.is_empty(), "only the running turn's");
    assert!(after.live.is_none());
    handle.send(Op::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resumed_session_has_each_sub_agents_final_node() {
    let dir = tmp("resume");
    let parent = Arc::new(MockProvider::new([
        answer(&[
            task("t1", "One", "Job one: report."),
            task("t2", "Two", "Job two: report."),
        ]),
        MockReply::text("Both."),
    ]));
    let model = by_task(
        parent,
        vec![
            ("Job one", Scripted::new([text("One.")])),
            ("Job two", Scripted::new([text("Two.")])),
        ],
    );
    let cfg = config(model, &dir, true);
    let paths = cfg.paths.clone();
    let handle = spawn(cfg);
    let (snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Two jobs", |_, _| Vec::new()).await;
    handle.send(Op::Shutdown);
    handle.closed().await;
    let log = paths
        .sessions_dir()
        .join(project_key(&dir))
        .join(format!("{}.jsonl", snap.session.id.0));
    let loaded = low_core::session::load(&log).unwrap();
    let kept: Vec<AgentNode> = loaded
        .items
        .iter()
        .flat_map(|i| i.shown.tools.iter())
        .filter_map(|t| t.agent.clone())
        .collect();
    // Kept in the order they ended.
    assert_eq!(kept.len(), 2);
    for (call, title) in [("t1", "One"), ("t2", "Two")] {
        let node = kept.iter().find(|n| n.call == call).expect("its node");
        assert_eq!(node.title, title);
        assert_eq!(node.status, AgentStatus::Done);
        assert_eq!(node, &last_node(&events, call), "as it was told last");
        let child = node.log.as_deref().expect("its log");
        assert!(Path::new(child).is_file(), "{child}");
        let trace = low_core::subagent::read_trace(Path::new(child)).unwrap();
        assert!(trace.steps.is_empty(), "it only reported");
    }
}

/// Four sub-agents' reports, each far past `[context] cloud_result_cap`, given back at once:
/// each is capped, and the parent's next request as the ChatGPT plan route would send it
/// stays under the route's 1 MiB body limit before any compression (plan 6.1, "Body
/// size").
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn four_reports_at_the_result_cap_keep_the_plan_routes_body_under_its_limit() {
    use low_providers::responses::{BODY_LIMIT, BodyOptions, build_body};
    let dir = tmp("body");
    let ids = ["t1", "t2", "t3", "t4"];
    let parent = Arc::new(MockProvider::new([
        answer(
            &ids.iter()
                .map(|id| task(id, id, &format!("Job {id}: report.")))
                .collect::<Vec<_>>(),
        ),
        MockReply::text("Read all four."),
    ]));
    // 400 KB each, in lines: ten times the cap's 10,000 tokens.
    let long = |id: &str| {
        format!(
            "Report {id}:\n{}",
            "The lexer peeks one token ahead.\n".repeat(12_000)
        )
    };
    let model = by_task(
        parent.clone(),
        ids.iter()
            .map(|id| {
                (
                    Box::leak(format!("Job {id}").into_boxed_str()) as &str,
                    Scripted::new([Step::After(
                        Duration::from_millis(200),
                        MockReply::text(long(id)),
                    )]) as Arc<dyn Provider>,
                )
            })
            .collect(),
    );
    let mut cfg = config(model.clone(), &dir, true);
    // The plan's window, so the four fit without compacting.
    cfg.window = 272_000;
    cfg.config.agents.parallel = 4;
    let handle = spawn(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let events = drive(&handle, &mut rx, "Four jobs", |_, _| Vec::new()).await;
    assert_eq!(reason(&events), StopReason::EndTurn);
    assert_eq!(model.seen.most(), 4, "all four at once");

    let cap_bytes = 10_000 * 4 * 2;
    for id in ids {
        let (_, text, _) = result_of(&parent, 1, id);
        assert!(
            text.contains(&format!("Report {id}:")),
            "{id}: {}",
            &text[..text.len().min(400)]
        );
        assert!(
            text.len() < cap_bytes && text.contains("omitted"),
            "{id}'s report is capped: {} bytes",
            text.len()
        );
    }
    let next = parent.requests.lock().unwrap()[1].clone();
    let body = serde_json::to_vec(&build_body(&next, &BodyOptions::default())).unwrap();
    assert!(
        (body.len() as u64) < BODY_LIMIT,
        "the parent's next body is {} bytes",
        body.len()
    );
    handle.send(Op::Shutdown);
}

/// A 429 halves a batch's limit; a quiet minute later one slot comes back, and a queued
/// sub-agent starts while the others still run (plan 2.5). On tokio's paused clock, so the
/// minute takes no time.
#[tokio::test(start_paused = true)]
async fn a_halved_limit_gives_a_slot_back_after_a_quiet_minute() {
    let dir = tmp("recover");
    let ids = ["t1", "t2", "t3", "t4", "t5"];
    let parent = Arc::new(MockProvider::new([
        answer(
            &ids.iter()
                .map(|id| task(id, id, &format!("Job {id}: report.")))
                .collect::<Vec<_>>(),
        ),
        MockReply::text("Done."),
    ]));
    let after = |secs: u64, id: &str| {
        Scripted::new([Step::After(
            Duration::from_secs(secs),
            MockReply::text(format!("Report {id}.")),
        )])
    };
    // t1 is refused once (the limit halves, 4 to 2), then reports; t2 ends at 20 s; t3
    // and t4 run on to 150 s. With two running and two allowed, t5 waits for the slot.
    let limited = Scripted::new([
        Step::Fail(ProviderError::Http {
            status: 429,
            body: "rate_limit_error: slow down".into(),
            retry_after: Some(1),
        }),
        text("Report t1."),
    ]);
    let routes: Vec<(&str, Arc<dyn Provider>)> = vec![
        ("Job t1", limited.clone()),
        ("Job t2", after(20, "t2")),
        ("Job t3", after(150, "t3")),
        ("Job t4", after(150, "t4")),
        ("Job t5", after(1, "t5")),
    ];
    let model = by_task(parent.clone(), routes);
    let mut cfg = config(model.clone(), &dir, true);
    cfg.config.agents.parallel = 4;
    let handle = spawn(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("Five jobs"));
    let mut events = Vec::new();
    tokio::time::timeout(Duration::from_secs(900), async {
        while let Some(e) = rx.recv().await {
            let done = matches!(e, Event::TurnFinished { .. });
            events.push(e);
            if done {
                break;
            }
        }
    })
    .await
    .expect("the turn ends");
    assert_eq!(reason(&events), StopReason::EndTurn);
    assert_eq!(
        notices(&events, "limiting requests"),
        [
            "The provider is limiting requests. Sub-agents now run 2 at a time and wait before they retry."
        ]
    );
    let refused = limited.failed_at.lock().unwrap()[0];
    let started = model.seen.started.lock().unwrap().clone();
    let t5 = started
        .iter()
        .find(|(who, _)| who == "Job t5")
        .map(|(_, at)| *at)
        .expect("t5 started");
    let waited = t5 - refused;
    assert!(
        waited >= Duration::from_secs(60) && waited < Duration::from_secs(150),
        "t5 started {waited:?} after the refusal: a minute on, before t3 and t4 ended"
    );
    // It ran beside t3 and t4: three at once, one more than the halved limit.
    let t5_running = position(
        &events,
        |e| matches!(e, Event::Agent(n) if n.call == "t5" && n.status == AgentStatus::Running),
    );
    let t3_done = position(
        &events,
        |e| matches!(e, Event::ToolFinished { call, .. } if call == "t3"),
    );
    assert!(t5_running < t3_done);
    for id in ids {
        assert_eq!(result_of(&parent, 1, id).1, format!("Report {id}."));
    }
    handle.send(Op::Shutdown);
}
