//! Watching one sub-agent (the plan for seamless history, 5.1): while it runs, the session's
//! handle attaches to its own engine (`EngineHandle::attach_agent`), a snapshot with the
//! text streaming now and its events from then on; once its batch ended, `subagent::watch`
//! reads its own log. Queued, it has neither; its log removed, it is missing. The host's
//! front reaches the children of the engine that woke behind it, and a watcher changes
//! nothing the session sends.
//!
//! Each sub-agent's requests go to its own model, picked by its prompt
//! ([`support::by_task`]); a [`Paced`] model streams the first part of an answer and waits
//! for the test before the rest. No network, a temporary `LOW_HOME`.

#[path = "support/subagents.rs"]
mod support;

use futures_util::StreamExt;
use low_core::config::{Config, Paths, SamplingProfiles};
use low_core::engine::{EngineConfig, EngineHandle, Extras, spawn_with};
use low_core::permissions::AutoBasis;
use low_core::subagent::{self, Children, Watch};
use low_providers::mock::{MockProvider, MockReply};
use low_providers::{
    CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
};
use low_types::{
    AgentNode, AgentStatus, BlockKind, CallSummary, ContentBlock, Decision, Event, ModelInfo,
    ModelRef, Op, PermissionMode, ProviderKind, StopReason, StreamEvent, TranscriptItem, Usage,
};
// Only the test that runs a command (Unix) uses these.
#[cfg(unix)]
use low_types::Pending;
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::by_task;
#[cfg(unix)]
use support::{Scripted, Step};
use tokio::sync::{Semaphore, mpsc};

const PATIENCE: Duration = Duration::from_secs(20);

/// A new folder; every name of the same length gives a path of the same length.
fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "low-agent-watch-{name}-{}-{:010}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn config(provider: Arc<dyn Provider>, cwd: &Path) -> EngineConfig {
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
        headless: false,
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

/// A session whose sub-agents go in `children`, which the test then looks into.
fn session(cfg: EngineConfig) -> (EngineHandle, Arc<Children>) {
    let children = Arc::new(Children::default());
    let handle = spawn_with(
        cfg,
        Extras {
            children: Some(children.clone()),
            ..Default::default()
        },
    );
    (handle, children)
}

fn task(id: &str, description: &str, prompt: &str) -> ContentBlock {
    let input = json!({"description": description, "prompt": prompt});
    ContentBlock::ToolUse {
        id: id.into(),
        name: "task".into(),
        raw: Some(input.to_string()),
        input,
    }
}

fn calls(blocks: Vec<ContentBlock>) -> MockReply {
    MockReply {
        blocks,
        stop: StopReason::ToolUse,
    }
}

// ---------------------------------------------------------------------------------------
// A model that waits in the middle of an answer

/// What a [`Paced`] model does for one request.
enum Pace {
    /// Answer at once.
    Reply(MockReply),
    /// Stream the first text, wait until [`Paced::release`], then the rest.
    Split(&'static str, &'static str),
}

/// A model that follows its script, one step a request. Its split answer waits after its
/// first part, which the engine has read once [`Paced::paused`] says so.
struct Paced {
    steps: Mutex<VecDeque<Pace>>,
    paused: Arc<AtomicBool>,
    go: Arc<Semaphore>,
    requests: Mutex<Vec<ChatRequest>>,
}

impl Paced {
    fn new(steps: impl IntoIterator<Item = Pace>) -> Arc<Self> {
        Arc::new(Paced {
            steps: Mutex::new(steps.into_iter().collect()),
            paused: Arc::new(AtomicBool::new(false)),
            go: Arc::new(Semaphore::new(0)),
            requests: Mutex::new(Vec::new()),
        })
    }

    fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    fn release(&self) {
        self.go.add_permits(1);
    }
}

#[async_trait::async_trait]
impl Provider for Paced {
    fn id(&self) -> &str {
        "mock"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Mock
    }
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![ModelInfo::simple("mock-model", 32_768)])
    }
    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        self.requests.lock().unwrap().push(req.clone());
        let step = self.steps.lock().unwrap().pop_front();
        let (first, rest) = match step {
            Some(Pace::Reply(r)) => return MockProvider::new([r]).stream(req, cancel).await,
            Some(Pace::Split(first, rest)) => (first, rest),
            None => return Err(ProviderError::Other("the script ended".into())),
        };
        let head = [
            StreamEvent::Started {
                model: "mock-model".into(),
                notes: false,
            },
            StreamEvent::BlockStart {
                index: 0,
                kind: BlockKind::Text,
            },
            StreamEvent::TextDelta {
                index: 0,
                text: first.into(),
            },
        ];
        let tail = [
            StreamEvent::TextDelta {
                index: 0,
                text: rest.into(),
            },
            StreamEvent::BlockStop {
                index: 0,
                block: ContentBlock::Text {
                    text: format!("{first}{rest}"),
                },
            },
            StreamEvent::Finished {
                stop: StopReason::EndTurn,
                usage: Usage {
                    input: 400,
                    output: 10,
                    ..Default::default()
                },
                timings: None,
                notes: Vec::new(),
            },
        ];
        let (paused, go) = (self.paused.clone(), self.go.clone());
        // Asked for its next event, the engine has read the first part.
        let wait = futures_util::stream::once(async move {
            paused.store(true, Ordering::SeqCst);
            go.acquire().await.unwrap().forget();
        })
        .filter_map(|_| async { None });
        Ok(Box::pin(
            futures_util::stream::iter(head.map(Ok))
                .chain(wait)
                .chain(futures_util::stream::iter(tail.map(Ok))),
        ))
    }
    fn cache_profile(&self) -> CacheProfile {
        MockProvider::new([]).cache_profile()
    }
}

// ---------------------------------------------------------------------------------------
// Driving a session

/// Receive the session's events into `seen` until `done` says so (checked after each
/// event, and every 20 ms). A request a sub-agent relays is allowed once when `allow`.
async fn until(
    handle: &EngineHandle,
    rx: &mut mpsc::UnboundedReceiver<Event>,
    seen: &mut Vec<Event>,
    allow: bool,
    mut done: impl FnMut(&[Event]) -> bool,
) {
    let waited = tokio::time::timeout(PATIENCE, async {
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            if done(seen) {
                return;
            }
            tokio::select! {
                e = rx.recv() => {
                    let e = e.expect("the engine stopped");
                    if let (true, Event::ApprovalRequested(r)) = (allow, &e) {
                        handle.send(Op::Approval {
                            request: r.id,
                            decision: Decision::AllowOnce,
                        });
                    }
                    seen.push(e);
                }
                _ = tick.tick() => {}
            }
        }
    })
    .await;
    if waited.is_err() {
        panic!("waited in vain: {seen:#?}");
    }
}

fn finished(seen: &[Event]) -> bool {
    matches!(seen.last(), Some(Event::TurnFinished { .. }))
}

/// The newest node of `call` the parent told.
fn node(seen: &[Event], call: &str) -> AgentNode {
    seen.iter()
        .rev()
        .find_map(|e| match e {
            Event::Agent(n) if n.call == call => Some(n.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no node for {call}"))
}

/// Every event of a watcher until its sub-agent's engine stops.
async fn drain(mut rx: mpsc::UnboundedReceiver<Event>) -> Vec<Event> {
    tokio::time::timeout(PATIENCE, async {
        let mut out = Vec::new();
        while let Some(e) = rx.recv().await {
            out.push(e);
        }
        out
    })
    .await
    .expect("the sub-agent's engine did not stop")
}

/// The transcript a watcher has: the snapshot's items, then what its events commit, each
/// answer with its calls as they finished (as a frontend rebuilds it).
fn rebuild(mut items: Vec<TranscriptItem>, events: &[Event]) -> Vec<TranscriptItem> {
    let mut labels: HashMap<String, Option<String>> = HashMap::new();
    for e in events {
        match e {
            Event::ItemCommitted(item) => match items.iter_mut().find(|i| i.id == item.id) {
                Some(i) => *i = item.clone(),
                None => items.push(item.clone()),
            },
            Event::ToolStarted { call, label, .. } => {
                labels.insert(call.clone(), label.clone());
            }
            Event::ToolFinished { call, summary } => {
                let asked = |i: &&mut TranscriptItem| {
                    i.message
                        .content
                        .iter()
                        .any(|b| matches!(b, ContentBlock::ToolUse { id, .. } if id == call))
                };
                if let Some(i) = items.iter_mut().rev().find(asked) {
                    i.shown.tools.push(CallSummary {
                        call: call.clone(),
                        summary: summary.clone(),
                        label: labels.remove(call).flatten(),
                        agent: None,
                    });
                }
            }
            _ => {}
        }
    }
    items
}

async fn eventually(what: &str, f: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while !f() {
        assert!(tokio::time::Instant::now() < deadline, "never: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// ---------------------------------------------------------------------------------------
// While it runs, and after

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attaching_mid_stream_gives_the_text_so_far_and_the_events_rebuild_the_rest() {
    let dir = tmp("stream");
    std::fs::write(dir.join("a.txt"), "alpha\n").unwrap();
    let parent = Arc::new(MockProvider::new([
        calls(vec![task("t1", "Look", "Job one: read a.txt and report.")]),
        MockReply::text("It reported."),
    ]));
    let child = Paced::new([
        Pace::Reply(MockReply::tool("c1", "read", json!({"path": "a.txt"}))),
        Pace::Split("The file says ", "alpha."),
    ]);
    let model = by_task(parent.clone(), vec![("Job one", child.clone())]);
    let (handle, children) = session(config(model, &dir));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    assert!(handle.attach_agent("t1").await.is_none(), "not started");

    handle.send(Op::user("Look at it"));
    let mut seen = Vec::new();
    until(&handle, &mut rx, &mut seen, false, |_| child.paused()).await;
    let (snap, events) = handle.attach_agent("t1").await.expect("it runs");
    let live = snap.live.clone().expect("its answer streams");
    assert_eq!(live.text, "The file says ");
    assert!(snap.busy);
    assert_eq!(
        snap.items.first().unwrap().message.text(),
        "Job one: read a.txt and report."
    );
    assert!(
        snap.items
            .iter()
            .any(|i| i.shown.tools.iter().any(|t| t.call == "c1")),
        "its read is in the snapshot"
    );
    assert_eq!(children.len(), 1);

    child.release();
    until(&handle, &mut rx, &mut seen, false, finished).await;
    let after = drain(events).await;
    assert!(
        after
            .iter()
            .any(|e| matches!(e, Event::TextDelta { text, .. } if text == "alpha."))
    );
    let rebuilt = rebuild(snap.items.clone(), &after);
    assert_eq!(
        rebuilt.last().unwrap().message.text(),
        "The file says alpha."
    );

    // Its batch ended: nothing live, nothing held.
    assert!(handle.attach_agent("t1").await.is_none());
    assert!(children.is_empty(), "the registry holds no handle");

    // From its log: the same transcript.
    let node = node(&seen, "t1");
    assert_eq!(node.status, AgentStatus::Done);
    let Watch::Saved(saved) = subagent::watch(&handle, &node).await else {
        panic!("not from its log");
    };
    assert_eq!(saved.items, rebuilt);
    assert_eq!(Some(&saved.session.id), node.session.as_ref());
    assert!(!saved.busy && saved.live.is_none() && saved.pending.is_empty());
    assert_eq!(saved.model, ModelRef::new("mock", "mock-model"));
    assert_eq!(
        subagent::saved(Path::new(node.log.as_deref().unwrap())).unwrap(),
        *saved
    );

    // Its log removed: missing.
    std::fs::remove_file(node.log.as_deref().unwrap()).unwrap();
    assert!(matches!(
        subagent::watch(&handle, &node).await,
        Watch::Missing
    ));
    assert!(subagent::saved(Path::new(node.log.as_deref().unwrap())).is_err());
    handle.send(Op::Shutdown);
    handle.closed().await;
    let _ = std::fs::remove_dir_all(&dir);
}

// The command is sh's (`sleep`): cmd on Windows has none, so it would end at once.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_answers_while_the_childs_request_waits_and_while_its_command_runs() {
    let dir = tmp("asking");
    let parent = Arc::new(MockProvider::new([
        calls(vec![task("t1", "Run it", "Job one: run it.")]),
        MockReply::text("It ran."),
    ]));
    let child = Scripted::new([
        Step::Reply(MockReply::tool(
            "c1",
            "bash",
            json!({"command": "sleep 1.5; touch ran.txt"}),
        )),
        Step::Reply(MockReply::text("Ran it.")),
    ]);
    let model = by_task(parent.clone(), vec![("Job one", child.clone())]);
    let (handle, children) = session(config(model, &dir));
    let (_snap, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("Run it"));
    let mut seen = Vec::new();
    until(&handle, &mut rx, &mut seen, false, |seen| {
        seen.iter()
            .any(|e| matches!(e, Event::ApprovalRequested(_)))
    })
    .await;

    // Its request waits for the user.
    let (asking, events) = handle.attach_agent("t1").await.expect("it waits");
    assert!(asking.busy);
    assert!(
        asking
            .pending
            .iter()
            .any(|p| matches!(p, Pending::Approval(a) if a.call.id == "c1")),
        "{:?}",
        asking.pending
    );
    assert_eq!(
        asking.live.as_ref().and_then(|l| l.tool.as_deref()),
        Some("c1")
    );
    let request = seen
        .iter()
        .find_map(|e| match e {
            Event::ApprovalRequested(r) => Some(r.id),
            _ => None,
        })
        .unwrap();
    handle.send(Op::Approval {
        request,
        decision: Decision::AllowOnce,
    });

    // Allowed, its command runs.
    let deadline = tokio::time::Instant::now() + PATIENCE;
    let running = loop {
        let (snap, _) = handle.attach_agent("t1").await.expect("it runs");
        if snap.pending.is_empty() {
            break snap;
        }
        assert!(tokio::time::Instant::now() < deadline, "never allowed");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert!(!dir.join("ran.txt").exists(), "the command has not ended");
    assert!(running.busy);
    assert_eq!(
        running.live.as_ref().and_then(|l| l.tool.as_deref()),
        Some("c1")
    );
    assert_eq!(children.len(), 1);

    until(&handle, &mut rx, &mut seen, false, finished).await;
    assert!(dir.join("ran.txt").is_file());
    let after = drain(events).await;
    assert!(
        after
            .iter()
            .any(|e| matches!(e, Event::ToolFinished { call, .. } if call == "c1"))
    );
    let rebuilt = rebuild(asking.items.clone(), &after);
    let node = node(&seen, "t1");
    let saved = subagent::saved(Path::new(node.log.as_deref().unwrap())).unwrap();
    assert_eq!(saved.items, rebuilt, "the same calls, as they finished");
    assert_eq!(rebuilt.last().unwrap().message.text(), "Ran it.");
    assert!(children.is_empty());
    handle.send(Op::Shutdown);
    handle.closed().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_child_is_not_started_and_none_is_live_once_the_batch_ends() {
    let dir = tmp("queued");
    let parent = Arc::new(MockProvider::new([
        calls(vec![
            task("t1", "One", "Job one: report."),
            task("t2", "Two", "Job two: report."),
        ]),
        MockReply::text("Both reported."),
    ]));
    let one = Paced::new([Pace::Split("One ", "reports.")]);
    let two = Paced::new([Pace::Reply(MockReply::text("Two reports."))]);
    let model = by_task(
        parent.clone(),
        vec![("Job one", one.clone()), ("Job two", two.clone())],
    );
    let mut cfg = config(model, &dir);
    cfg.config.agents.parallel = 1;
    let (handle, children) = session(cfg);
    let (_snap, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("Ask both"));
    let mut seen = Vec::new();
    // The first streams; the nodes may be announced a moment after.
    let announced = |seen: &[Event], call: &str| {
        seen.iter()
            .any(|e| matches!(e, Event::Agent(n) if n.call == call))
    };
    until(&handle, &mut rx, &mut seen, false, |s| {
        one.paused() && announced(s, "t1") && announced(s, "t2")
    })
    .await;

    // The second waits for the first's slot: no engine, no log.
    let queued = node(&seen, "t2");
    assert_eq!(queued.status, AgentStatus::Queued);
    assert!(handle.attach_agent("t2").await.is_none());
    assert!(matches!(
        subagent::watch(&handle, &queued).await,
        Watch::NotStarted
    ));
    assert!(handle.attach_agent("t9").await.is_none(), "no such call");
    let running = node(&seen, "t1");
    match subagent::watch(&handle, &running).await {
        Watch::Live(snap, _) => assert_eq!(snap.live.unwrap().text, "One "),
        other => panic!("not live: {other:?}"),
    }
    assert_eq!(children.len(), 1);

    one.release();
    until(&handle, &mut rx, &mut seen, false, finished).await;
    assert!(handle.attach_agent("t1").await.is_none());
    assert!(handle.attach_agent("t2").await.is_none());
    assert!(children.is_empty());
    for (call, said) in [("t1", "One reports."), ("t2", "Two reports.")] {
        let Watch::Saved(snap) = subagent::watch(&handle, &node(&seen, call)).await else {
            panic!("{call} is not from its log");
        };
        assert_eq!(snap.items.last().unwrap().message.text(), said);
    }
    // A node that never started has no log.
    let never = AgentNode::queued("t3", 1, "Three");
    assert!(matches!(
        subagent::watch(&handle, &never).await,
        Watch::NotStarted
    ));
    handle.send(Op::Shutdown);
    handle.closed().await;
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------
// Through the host, across a hibernation

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hosts_front_reaches_the_children_of_the_engine_that_woke() {
    use low_core::host::{Host, HostConfig};
    use low_core::secrets::MemoryKeyStore;
    use low_core::wiring::{ModelRequest, Target};
    use low_types::OpenSession;

    let home = tmp("host");
    std::fs::create_dir_all(home.join("config")).unwrap();
    std::fs::write(
        home.join("config/config.toml"),
        "default_model = \"mock/mock-model\"\n",
    )
    .unwrap();
    let parent = Arc::new(MockProvider::new([
        MockReply::text("Hello."),
        calls(vec![task("t1", "Look", "Job one: look.")]),
        MockReply::text("It looked."),
    ]));
    let child = Paced::new([Pace::Split("Looking ", "done.")]);
    let model = by_task(parent.clone(), vec![("Job one", child.clone())]);
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    let mut cfg = HostConfig::new(paths);
    cfg.key_store = Some(Arc::new(MemoryKeyStore::new()));
    cfg.hibernate_after = Some(Duration::from_millis(200));
    cfg.targets = Some(Arc::new(move |_req: &ModelRequest| {
        Ok(Target {
            provider: model.clone(),
            model: "mock-model".into(),
            kind: ProviderKind::Mock,
            label: "mock/mock-model".into(),
            thinking: None,
            sampling: Default::default(),
            window: 32_768,
            read_tps: Some(1000.0),
            server: None,
            owned_server: None,
            pricing: None,
        })
    }));
    let (host, _app) = Host::start(cfg);
    let dir = home.join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    let project = host.add_project(&dir).unwrap().id;
    let a = host
        .open(OpenSession::New {
            profile: None,
            project,
            model: None,
        })
        .await
        .unwrap();
    host.set_viewed(&a.id, true);
    let (_snap, mut rx) = a.engine.attach().await.unwrap();
    a.engine.send(Op::user("Hello"));
    let mut seen = Vec::new();
    until(&a.engine, &mut rx, &mut seen, false, finished).await;

    // Nobody views it: it hibernates, and looking for a child does not wake it.
    host.set_viewed(&a.id, false);
    eventually("it hibernates", || host.is_hibernating(&a.id)).await;
    assert!(a.engine.attach_agent("t1").await.is_none());
    assert!(host.is_hibernating(&a.id));

    // Its next turn wakes it, and the front reaches the new engine's child.
    seen.clear();
    a.engine.send(Op::user("Look"));
    until(&a.engine, &mut rx, &mut seen, false, |_| child.paused()).await;
    assert!(!host.is_hibernating(&a.id));
    let (snap, _events) = a.engine.attach_agent("t1").await.expect("it runs");
    assert_eq!(snap.live.unwrap().text, "Looking ");
    assert_eq!(snap.items.first().unwrap().message.text(), "Job one: look.");

    child.release();
    until(&a.engine, &mut rx, &mut seen, false, finished).await;
    assert!(a.engine.attach_agent("t1").await.is_none());
    let Watch::Saved(saved) = subagent::watch(&a.engine, &node(&seen, "t1")).await else {
        panic!("not from its log");
    };
    assert_eq!(saved.items.last().unwrap().message.text(), "Looking done.");
    host.shutdown().await;
    let _ = std::fs::remove_dir_all(&home);
}

// ---------------------------------------------------------------------------------------
// The prompt cache

/// The bodies of every request of one batch, as Anthropic's adapter builds them, by model:
/// the parent's, then each sub-agent's. Its session ids and folders are put as names, so
/// two runs compare byte for byte.
async fn one_batch(name: &str, watched: bool) -> Vec<Vec<String>> {
    let dir = tmp(name);
    std::fs::write(dir.join("a.txt"), "alpha\n").unwrap();
    let parent = Arc::new(MockProvider::new([
        calls(vec![
            task("t1", "One", "Job one: read a.txt and report."),
            task("t2", "Two", "Job two: report."),
        ]),
        MockReply::text("Both reported."),
    ]));
    let one = Paced::new([
        Pace::Reply(MockReply::tool("c1", "read", json!({"path": "a.txt"}))),
        Pace::Split("The file says ", "alpha."),
    ]);
    let two = Paced::new([Pace::Reply(MockReply::text("Two reports."))]);
    let model = by_task(
        parent.clone(),
        vec![("Job one", one.clone()), ("Job two", two.clone())],
    );
    let (handle, children) = session(config(model, &dir));
    let (snap, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("Ask both"));
    let mut seen = Vec::new();
    until(&handle, &mut rx, &mut seen, true, |_| one.paused()).await;
    let mut watcher = None;
    if watched {
        let (live, events) = handle.attach_agent("t1").await.expect("it runs");
        assert_eq!(live.live.unwrap().text, "The file says ");
        watcher = Some(tokio::spawn(drain(events)));
    }
    one.release();
    until(&handle, &mut rx, &mut seen, true, finished).await;
    if let Some(w) = watcher {
        let events = w.await.unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::ItemCommitted(_))));
    }
    assert!(children.is_empty());
    handle.send(Op::Shutdown);
    handle.closed().await;

    // The folder as JSON writes it too: on Windows its backslashes are doubled there.
    let folder = dir.display().to_string();
    let in_json = serde_json::Value::String(folder.clone()).to_string();
    let mut names: Vec<(String, String)> = vec![
        (snap.session.id.0.clone(), "<parent>".into()),
        (in_json.trim_matches('"').to_string(), "<dir>".into()),
        (folder, "<dir>".into()),
    ];
    for call in ["t1", "t2"] {
        let id = node(&seen, call).session.expect("it started").0;
        names.push((id, format!("<{call}>")));
    }
    let bodies = |requests: &[ChatRequest]| -> Vec<String> {
        requests
            .iter()
            .map(|r| {
                let mut body = low_providers::anthropic::build_body(r, false).to_string();
                for (from, to) in &names {
                    body = body.replace(from.as_str(), to);
                }
                body
            })
            .collect()
    };
    let out = vec![
        bodies(&parent.requests.lock().unwrap()),
        bodies(&one.requests.lock().unwrap()),
        bodies(&two.requests.lock().unwrap()),
    ];
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_watcher_changes_no_request_the_batch_sends() {
    let alone = one_batch("cache-0", false).await;
    let watched = one_batch("cache-1", true).await;
    assert_eq!(
        alone.iter().map(Vec::len).collect::<Vec<_>>(),
        [2, 2, 1],
        "the parent's two, the reader's two, the other's one"
    );
    for (i, (a, w)) in alone.iter().zip(&watched).enumerate() {
        for (k, (a, w)) in a.iter().zip(w).enumerate() {
            assert!(a == w, "model {i}, request {k} differs:\n{a}\n{w}");
        }
    }
    assert_eq!(alone, watched);
}
