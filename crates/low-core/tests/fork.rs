//! A forked session reads its parent's cache (plan-finish F5-02): a session runs two
//! turns, a fork is made after the first turn's answer, and the fork's first request is
//! a byte prefix match of the parent's second-turn request up to the fork point: the same
//! system prompt, tools and settings, and the same messages through that answer.
//!
//! A scripted provider in memory, a temporary `LOW_HOME`, no network.

use low_core::config::{Config, Paths};
use low_core::engine::{self, EngineHandle, Extras};
use low_core::session;
use low_core::wiring::{SessionOptions, Target};
use low_providers::ChatRequest;
use low_providers::mock::{MockProvider, MockReply};
use low_types::{Event, Op, Origin, PermissionMode, ProviderKind};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

const PATIENCE: Duration = Duration::from_secs(30);

struct Dirs {
    root: PathBuf,
    cwd: PathBuf,
    paths: Paths,
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn dirs(tag: &str) -> Dirs {
    let root = std::env::temp_dir().join(format!(
        "low-fork-{tag}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    let cwd = root.join("proj");
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::write(cwd.join("a.txt"), "alpha\n").unwrap();
    let home = root.join("home");
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| home.clone()), None);
    Dirs { root, cwd, paths }
}

fn target(mock: Arc<MockProvider>) -> Target {
    Target {
        provider: mock,
        model: "mock-model".into(),
        kind: ProviderKind::Mock,
        label: "mock/mock-model".into(),
        thinking: None,
        sampling: Default::default(),
        window: 200_000,
        read_tps: None,
        server: None,
        owned_server: None,
        pricing: None,
    }
}

fn start(
    d: &Dirs,
    mock: Arc<MockProvider>,
    resume: Option<session::LoadedSession>,
) -> EngineHandle {
    let mut opts = SessionOptions::new(d.cwd.clone());
    opts.mode = Some(PermissionMode::Ask);
    let mut cfg =
        low_core::wiring::engine_config(&opts, &Config::default(), &d.paths, &target(mock), resume)
            .unwrap();
    cfg.headless = true;
    engine::spawn_with(cfg, Extras::default())
}

async fn turn(rx: &mut mpsc::UnboundedReceiver<Event>) {
    tokio::time::timeout(PATIENCE, async {
        while let Some(e) = rx.recv().await {
            if matches!(e, Event::TurnFinished { .. }) {
                return;
            }
        }
        panic!("the engine stopped before the turn ended");
    })
    .await
    .expect("the turn ends in time");
}

/// The parent: turn 1 reads a file and answers, turn 2 asks again. Its log, and what the
/// provider was sent.
async fn parent(d: &Dirs) -> (PathBuf, Vec<ChatRequest>) {
    let mock = Arc::new(MockProvider::new([
        MockReply::tool("c1", "read", json!({"path": "a.txt"})),
        MockReply::text("done one"),
        MockReply::text("done two"),
    ]));
    let handle = start(d, mock.clone(), None);
    let (snap, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::user("read a.txt"));
    turn(&mut rx).await;
    handle.send(Op::user("and then?"));
    turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;
    let log = d
        .paths
        .sessions_dir()
        .join(engine::project_key(&d.cwd))
        .join(format!("{}.jsonl", snap.session.id.0));
    let requests = mock.requests.lock().unwrap().clone();
    (log, requests)
}

/// Fork `log` after turn 1's answer and send `text` in the fork: the fork's log and its
/// first request.
async fn forked(d: &Dirs, log: &Path, text: &str) -> (session::LoadedSession, ChatRequest) {
    let loaded = session::load(log).unwrap();
    let answer = loaded
        .items
        .iter()
        .rfind(|i| i.turn == 1 && i.origin == Origin::Assistant)
        .unwrap()
        .id;
    let meta = low_core::fork::fork_log(log, Some(answer)).unwrap();
    assert_eq!(meta.forked_from, loaded.info.as_ref().map(|i| i.id.clone()));
    assert_eq!(meta.model, loaded.model, "the same model");
    let fork_log = log.with_file_name(format!("{}.jsonl", meta.id.0));
    let fork = session::load(&fork_log).unwrap();
    let mock = Arc::new(MockProvider::new([MockReply::text("done two, forked")]));
    let handle = start(d, mock.clone(), Some(fork.clone()));
    let (snap, mut rx) = handle.attach().await.unwrap();
    assert_eq!(snap.session.id, meta.id);
    handle.send(Op::user(text));
    turn(&mut rx).await;
    handle.send(Op::Shutdown);
    handle.closed().await;
    let first = mock.requests.lock().unwrap()[0].clone();
    (fork, first)
}

fn messages(req: &ChatRequest) -> Vec<Value> {
    req.messages
        .iter()
        .map(|m| serde_json::to_value(m).unwrap())
        .collect()
}

fn common_prefix(a: &str, b: &str) -> usize {
    a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forks_first_request_is_a_byte_prefix_match_of_the_parents_up_to_the_fork_point() {
    let d = dirs("prefix");
    let (log, parent_requests) = parent(&d).await;
    assert_eq!(parent_requests.len(), 3, "a call, its answer, and turn 2");
    let parent = &parent_requests[2];
    let (fork, first) = forked(&d, &log, "So, in the fork?").await;
    assert_eq!(
        fork.items.len(),
        4,
        "turn 1: the message, the call, its result, the answer"
    );

    // The same system prompt, in its two cached parts, the same tools and settings.
    assert_eq!(first.model, parent.model);
    assert_eq!(first.system, parent.system);
    assert_eq!(first.system_parts, parent.system_parts);
    assert_eq!(
        serde_json::to_string(&*first.tools).unwrap(),
        serde_json::to_string(&*parent.tools).unwrap()
    );
    assert_eq!(first.max_output, parent.max_output);
    // The same messages through the answer the fork was made at; only the new one differs.
    let (a, b) = (messages(parent), messages(&first));
    assert_eq!(a.len(), 5);
    assert_eq!(b.len(), 5);
    assert_eq!(a[..4], b[..4]);
    assert_ne!(a[4], b[4]);

    // As the provider is sent it: the bodies agree byte for byte up to the new message.
    let (pa, pb) = (
        low_providers::anthropic::build_body(parent, false).to_string(),
        low_providers::anthropic::build_body(&first, false).to_string(),
    );
    let at = pb.find("So, in the fork?").unwrap();
    let answer = pb.find("done one").unwrap();
    let same = common_prefix(&pa, &pb);
    assert!(
        same > answer && same <= at,
        "the bodies part at byte {same}; the fork's answer is at {answer}, its new message at {at}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ENG: the engine seeds the cache key from LoadedSession::cache_seed"]
async fn a_fork_sends_its_parents_cache_key() {
    let d = dirs("key");
    let (log, parent_requests) = parent(&d).await;
    let (fork, first) = forked(&d, &log, "and then?").await;
    assert!(fork.cache_seed.is_some());
    assert!(parent_requests[2].cache_key.is_some());
    assert_eq!(first.cache_key, parent_requests[2].cache_key);
}
