//! A sub-agent on a local model (`[agents] local = true`) uses its parent's turn of the
//! model (`local_gate`): its requests never queue behind the parent that waits for it, and
//! another session still waits for the parent's turn to end.
//!
//! The model is a `MockProvider` behind a recorder that notes every request and how many
//! run at once; the hub's starter is a fake that "starts" it at once. No server runs.

use low_core::config::{Config, Paths};
use low_core::host::{Host, HostConfig, SessionHandle};
use low_core::local::{self, LocalSetupError, LocalTarget};
use low_core::local_hub::{HubTimes, LoadProgress, Starter};
use low_core::secrets::MemoryKeyStore;
use low_core::wiring::{ModelRequest, Target};
use low_local::server::ServerRecord;
use low_providers::mock::{MockProvider, MockReply};
use low_providers::{
    CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
};
use low_types::{AppEvent, Event, ModelInfo, Op, OpenSession, ProviderKind, SessionStatus};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Seen {
    now: AtomicUsize,
    most: AtomicUsize,
    /// (which model, a sub-agent's request) of every request, in order.
    requests: Mutex<Vec<(usize, bool)>>,
}

struct Answering(Arc<Seen>);

impl Drop for Answering {
    fn drop(&mut self) {
        self.0.now.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A local model that takes `delay` to answer.
struct Recorder {
    n: usize,
    inner: MockProvider,
    delay: Duration,
    seen: Arc<Seen>,
}

#[async_trait::async_trait]
impl Provider for Recorder {
    fn id(&self) -> &str {
        "local"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::LlamaServer
    }
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        self.inner.list_models().await
    }
    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        use futures_util::StreamExt;
        if req.max_output == 1 {
            return Err(ProviderError::Other("no pre-warms here".into()));
        }
        let child = req.system.contains("LOW sub-agent");
        self.seen.requests.lock().unwrap().push((self.n, child));
        let now = self.seen.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.seen.most.fetch_max(now, Ordering::SeqCst);
        let guard = Answering(self.seen.clone());
        tokio::time::sleep(self.delay).await;
        let inner = self.inner.stream(req, cancel).await?;
        Ok(Box::pin(inner.map(move |e| {
            let _ = &guard;
            e
        })))
    }
    fn cache_profile(&self) -> CacheProfile {
        self.inner.cache_profile()
    }
}

struct Instant;

#[async_trait::async_trait]
impl Starter for Instant {
    async fn ensure(
        &self,
        cfg: &Config,
        model: &str,
        _progress: &dyn LoadProgress,
        _cancel: &CancellationToken,
    ) -> Result<LocalTarget, LocalSetupError> {
        let rec = ServerRecord {
            model_id: model.into(),
            pid: std::process::id(),
            port: 9,
            api_key: "key".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            model_path: "/models/tiny.gguf".into(),
            spec_hash: "fake".into(),
            log: "/dev/null".into(),
            started_unix: 1,
            n_ctx: Some(32_768),
        };
        Ok(local::target_of(cfg, rec, true, None))
    }
    async fn stop(&self, _model: &str) -> Result<bool, LocalSetupError> {
        Ok(true)
    }
    fn list(&self) -> Vec<ServerRecord> {
        Vec::new()
    }
    fn alive(&self, _record: &ServerRecord) -> bool {
        true
    }
    fn manages(&self, model: &str) -> bool {
        model == "tiny"
    }
}

struct Rig {
    home: PathBuf,
    host: Host,
    rx: mpsc::UnboundedReceiver<AppEvent>,
    seen: Arc<Seen>,
    project: low_types::ProjectId,
    log: Vec<AppEvent>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// A host whose sessions use `local/tiny` with sub-agents on; the n-th model made answers
/// with `replies(n)`.
async fn rig(tag: &str, replies: impl Fn(usize) -> Vec<MockReply> + Send + Sync + 'static) -> Rig {
    let home = std::env::temp_dir().join(format!("low-agents-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("config")).unwrap();
    std::fs::write(
        home.join("config/config.toml"),
        "default_model = \"local/tiny\"\n\n[agents]\nlocal = true\n\n[[local.models]]\nid = \"tiny\"\npath = \"/models/tiny.gguf\"\n",
    )
    .unwrap();
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    let seen = Arc::new(Seen::default());
    let made = Arc::new(AtomicUsize::new(0));
    let s = seen.clone();
    let mut cfg = HostConfig::new(paths);
    cfg.key_store = Some(Arc::new(MemoryKeyStore::new()));
    cfg.starter = Some(Arc::new(Instant));
    cfg.hub_times = Some(HubTimes {
        lend_after: Duration::from_secs(20),
        ..HubTimes::default()
    });
    cfg.targets = Some(Arc::new(move |_req: &ModelRequest| {
        let n = made.fetch_add(1, Ordering::SeqCst);
        Ok(Target {
            provider: Arc::new(Recorder {
                n,
                inner: MockProvider::new(replies(n)),
                delay: Duration::from_millis(150),
                seen: s.clone(),
            }),
            model: "tiny".into(),
            kind: ProviderKind::LlamaServer,
            label: "local/tiny".into(),
            thinking: None,
            sampling: Default::default(),
            window: 32_768,
            read_tps: Some(100.0),
            server: None,
            owned_server: None,
            pricing: None,
        })
    }));
    let (host, rx) = Host::start(cfg);
    let dir = home.join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    let project = host.add_project(&dir).unwrap().id;
    Rig {
        home,
        host,
        rx,
        seen,
        project,
        log: Vec::new(),
    }
}

impl Rig {
    async fn open(&self) -> SessionHandle {
        self.host
            .open(OpenSession::New {
                profile: None,
                project: self.project.clone(),
                model: None,
            })
            .await
            .unwrap()
    }

    async fn wait_for(&mut self, mut f: impl FnMut(&AppEvent) -> bool) -> AppEvent {
        let (rx, log) = (&mut self.rx, &mut self.log);
        tokio::time::timeout(PATIENCE, async {
            loop {
                let e = rx.recv().await.expect("the host stopped");
                log.push(e.clone());
                if f(&e) {
                    return e;
                }
            }
        })
        .await
        .expect("timed out")
    }

    async fn status(&mut self, id: &low_types::SessionId, want: SessionStatus) {
        let id = id.clone();
        self.wait_for(
            |e| matches!(e, AppEvent::Status { id: i, status, .. } if *i == id && *status == want),
        )
        .await;
    }

    fn statuses_of(&self, id: &low_types::SessionId) -> Vec<SessionStatus> {
        self.log
            .iter()
            .filter_map(|e| match e {
                AppEvent::Status { id: i, status, .. } if i == id => Some(*status),
                _ => None,
            })
            .collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sub_agent_uses_its_parents_turn_of_the_local_model() {
    let mut r = rig("lease", |n| {
        if n == 0 {
            vec![
                MockReply::tool(
                    "t1",
                    "task",
                    serde_json::json!({"description": "Look", "prompt": "Say what you see."}),
                ),
                MockReply::text("Report: nothing to see."),
                MockReply::text("The sub-agent saw nothing."),
            ]
        } else {
            vec![MockReply::text("hello")]
        }
    })
    .await;
    let a = r.open().await;
    let b = r.open().await;
    let (_snap, mut events) = a.engine.attach().await.unwrap();
    a.engine.send(Op::user("look around"));
    // a's turn has the model, and its task has started, before b asks.
    tokio::time::timeout(PATIENCE, async {
        loop {
            if let Some(Event::ToolStarted { name, .. }) = events.recv().await
                && name == "task"
            {
                return;
            }
        }
    })
    .await
    .expect("the task started");
    b.engine.send(Op::user("hi"));
    r.status(&b.id, SessionStatus::Queued).await;
    r.status(&a.id, SessionStatus::Finished).await;
    r.status(&b.id, SessionStatus::Finished).await;

    let requests = r.seen.requests.lock().unwrap().clone();
    assert_eq!(
        requests,
        [(0, false), (0, true), (0, false), (1, false)],
        "the child's request ran inside a's turn, b's after it"
    );
    assert_eq!(r.seen.most.load(Ordering::SeqCst), 1, "never two at once");
    assert!(!r.statuses_of(&a.id).contains(&SessionStatus::Queued));
    assert!(r.statuses_of(&b.id).contains(&SessionStatus::Queued));
    r.host.shutdown().await;
}

/// Two `task` calls in one answer on a local model queue and run one at a time, in call
/// order, each on its parent's turn of the model; the conversation's re-read is said once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_model_runs_them_one_at_a_time() {
    let r = rig("batch", |n| {
        if n == 0 {
            vec![
                MockReply {
                    blocks: ["t1", "t2"]
                        .iter()
                        .map(|id| low_types::ContentBlock::ToolUse {
                            id: (*id).into(),
                            name: "task".into(),
                            input: serde_json::json!({"description": id, "prompt": format!("Look {id}.")}),
                            raw: None,
                        })
                        .collect(),
                    stop: low_types::StopReason::ToolUse,
                },
                MockReply::text("Report one."),
                MockReply::text("Report two."),
                MockReply::text("Both saw nothing."),
            ]
        } else {
            Vec::new()
        }
    })
    .await;
    let a = r.open().await;
    let (_snap, mut events) = a.engine.attach().await.unwrap();
    a.engine.send(Op::user("look twice"));
    let seen = tokio::time::timeout(PATIENCE, async {
        let mut seen = Vec::new();
        while let Some(e) = events.recv().await {
            let done = matches!(e, Event::TurnFinished { .. });
            seen.push(e);
            if done {
                return seen;
            }
        }
        seen
    })
    .await
    .expect("the turn ended");

    let requests = r.seen.requests.lock().unwrap().clone();
    assert_eq!(
        requests,
        [(0, false), (0, true), (0, true), (0, false)],
        "both children inside a's turn, one after the other"
    );
    assert_eq!(r.seen.most.load(Ordering::SeqCst), 1, "never two at once");
    // The second was queued until the first ended.
    let running = |call: &str| {
        seen.iter()
            .position(|e| matches!(e, Event::Agent(n) if n.call == call && n.status == low_types::AgentStatus::Running))
            .unwrap()
    };
    let first_end = seen
        .iter()
        .position(|e| matches!(e, Event::ToolFinished { call, .. } if call == "t1"))
        .unwrap();
    assert!(running("t1") < first_end && first_end < running("t2"));
    let rereads = seen
        .iter()
        .filter(|e| matches!(e, Event::Notice { text, .. } if text.contains("used the local model's cache")))
        .count();
    assert_eq!(rereads, 1, "said once, after the batch");
    r.host.shutdown().await;
}
