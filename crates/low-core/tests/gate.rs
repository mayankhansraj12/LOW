//! Sessions on one local model take turns (`local_gate`), the focused session's prompt is
//! pre-warmed while the model is free, and idle sessions nobody views hibernate.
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
use low_types::{
    AppEvent, Decision, Event, ModelInfo, Op, OpenSession, ProviderKind, SessionId, SessionStatus,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

const PATIENCE: Duration = Duration::from_secs(10);

/// What every model of a rig saw.
#[derive(Default)]
struct Seen {
    /// Requests answering now, and the most there ever were.
    now: AtomicUsize,
    most: AtomicUsize,
    /// (which model, a pre-warm, the request's text) of every request, in order.
    requests: Mutex<Vec<(usize, bool, String)>>,
}

impl Seen {
    fn prewarms(&self) -> Vec<usize> {
        let r = self.requests.lock().unwrap();
        r.iter()
            .filter(|(_, p, _)| *p)
            .map(|(m, _, _)| *m)
            .collect()
    }
}

/// Counts down `now` when the answer is done with.
struct Answering(Arc<Seen>);

impl Drop for Answering {
    fn drop(&mut self) {
        self.0.now.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A local model: a `MockProvider` that takes `delay` to answer, noting what it is asked.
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
        let prewarm = req.max_output == 1;
        let text = serde_json::to_string(&*req.messages).unwrap_or_default();
        self.seen
            .requests
            .lock()
            .unwrap()
            .push((self.n, prewarm, text));
        let now = self.seen.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.seen.most.fetch_max(now, Ordering::SeqCst);
        let guard = Answering(self.seen.clone());
        tokio::time::sleep(self.delay).await;
        if prewarm {
            drop(guard);
            return Err(ProviderError::Other("pre-warmed".into()));
        }
        let inner = self.inner.stream(req, cancel).await?;
        // The answer counts as running until the engine is done with it.
        Ok(Box::pin(inner.map(move |e| {
            let _ = &guard;
            e
        })))
    }
    fn cache_profile(&self) -> CacheProfile {
        self.inner.cache_profile()
    }
}

/// "Starts" every model at once and says it runs.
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
    /// Every event `wait_for` went past.
    log: Vec<AppEvent>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// A host whose sessions use `local/tiny`; the n-th model made (counting from 0) answers
/// with `replies(n)` after `delay`.
async fn rig(
    tag: &str,
    delay: Duration,
    lend_after: Duration,
    hibernate_after: Option<Duration>,
    replies: impl Fn(usize) -> Vec<MockReply> + Send + Sync + 'static,
) -> Rig {
    let home = std::env::temp_dir().join(format!("low-gate-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("config")).unwrap();
    std::fs::write(
        home.join("config/config.toml"),
        "default_model = \"local/tiny\"\n\n[[local.models]]\nid = \"tiny\"\npath = \"/models/tiny.gguf\"\n",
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
        lend_after,
        ..HubTimes::default()
    });
    cfg.hibernate_after = hibernate_after;
    cfg.targets = Some(Arc::new(move |_req: &ModelRequest| {
        let n = made.fetch_add(1, Ordering::SeqCst);
        Ok(Target {
            provider: Arc::new(Recorder {
                n,
                inner: MockProvider::new(replies(n)),
                delay,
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

    async fn status(&mut self, id: &SessionId, want: SessionStatus) -> Option<String> {
        let id = id.clone();
        match self
            .wait_for(
                |e| matches!(e, AppEvent::Status { id: i, status, .. } if *i == id && *status == want),
            )
            .await
        {
            AppEvent::Status { detail, .. } => detail,
            _ => unreachable!(),
        }
    }

    fn statuses_of(&self, id: &SessionId) -> Vec<SessionStatus> {
        self.log
            .iter()
            .filter_map(|e| match e {
                AppEvent::Status { id: i, status, .. } if i == id => Some(*status),
                _ => None,
            })
            .collect()
    }

    fn queues(&self) -> Vec<(Option<SessionId>, Vec<SessionId>)> {
        self.log
            .iter()
            .filter_map(|e| match e {
                AppEvent::Queue {
                    model,
                    holder,
                    waiting,
                } if model == "tiny" => Some((holder.clone(), waiting.clone())),
                _ => None,
            })
            .collect()
    }
}

async fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let until = tokio::time::Instant::now() + PATIENCE;
    while !f() {
        assert!(tokio::time::Instant::now() < until, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn say(s: &SessionHandle, text: &str) {
    s.engine.send(Op::UserMessage { text: text.into() });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_sessions_on_one_model_never_interleave_and_the_second_is_queued() {
    let mut r = rig(
        "turns",
        Duration::from_millis(300),
        Duration::from_secs(20),
        None,
        |_| vec![MockReply::text("one"), MockReply::text("two")],
    )
    .await;
    let a = r.open().await;
    let b = r.open().await;
    say(&a, "hi");
    // a's turn has the model before b asks.
    r.wait_for(|e| {
        matches!(
            e,
            AppEvent::Queue {
                holder: Some(_),
                ..
            }
        )
    })
    .await;
    say(&b, "hi");
    let detail = r.status(&b.id, SessionStatus::Queued).await;
    assert_eq!(detail.as_deref(), Some("Queued for tiny"));
    r.status(&a.id, SessionStatus::Finished).await;
    r.status(&b.id, SessionStatus::Finished).await;
    r.wait_for(
        |e| matches!(e, AppEvent::Queue { holder: None, waiting, .. } if waiting.is_empty()),
    )
    .await;
    assert_eq!(r.seen.most.load(Ordering::SeqCst), 1, "never two at once");
    assert!(r.statuses_of(&b.id).contains(&SessionStatus::Queued));
    assert!(!r.statuses_of(&a.id).contains(&SessionStatus::Queued));
    let q = r.queues();
    assert!(
        q.contains(&(Some(a.id.clone()), vec![b.id.clone()])),
        "{q:?}"
    );
    assert!(q.contains(&(Some(b.id.clone()), vec![])), "{q:?}");
    assert_eq!(q.last(), Some(&(None, vec![])));
    // The overview says the same.
    let u = r.host.local_hub().usage("tiny");
    assert_eq!((u.holder, u.queued), (None, vec![]));
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_model_is_lent_while_its_holder_waits_for_an_approval() {
    let mut r = rig(
        "lend",
        Duration::from_millis(50),
        Duration::from_millis(400),
        None,
        |n| {
            if n == 0 {
                vec![
                    MockReply::tool(
                        "c1",
                        "bash",
                        serde_json::json!({ "command": "touch made.txt" }),
                    ),
                    MockReply::text("done after approval"),
                ]
            } else {
                vec![MockReply::text("done")]
            }
        },
    )
    .await;
    let a = r.open().await;
    let b = r.open().await;
    let (_snap, mut events) = a.engine.attach().await.unwrap();
    say(&a, "make a file");
    r.status(&a.id, SessionStatus::NeedsApproval).await;
    say(&b, "hi");
    r.status(&b.id, SessionStatus::Queued).await;
    // After the grace period b has the model and finishes while a still waits.
    r.status(&b.id, SessionStatus::Finished).await;
    assert_eq!(r.host.status(&a.id), SessionStatus::NeedsApproval);
    let request = tokio::time::timeout(PATIENCE, async {
        loop {
            if let Some(Event::ApprovalRequested(q)) = events.recv().await {
                return q.id;
            }
        }
    })
    .await
    .unwrap();
    a.engine.send(Op::Approval {
        request,
        decision: Decision::AllowOnce,
    });
    r.status(&a.id, SessionStatus::Finished).await;
    assert_eq!(r.seen.most.load(Ordering::SeqCst), 1);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_focused_session_is_prewarmed_once_per_epoch_while_the_model_is_free() {
    let mut r = rig(
        "warm",
        Duration::from_millis(200),
        Duration::from_secs(20),
        None,
        |_| {
            vec![
                MockReply::text("one"),
                MockReply::text("two"),
                MockReply::text("three"),
            ]
        },
    )
    .await;
    let a = r.open().await; // model 0
    let b = r.open().await; // model 1
    let c = r.open().await; // model 2

    // Not ready yet: nothing to warm, and focusing never starts the server.
    r.host.focus(&b.id);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(r.seen.prewarms().is_empty());

    say(&a, "hi");
    r.status(&a.id, SessionStatus::Finished).await;
    r.host.focus(&b.id);
    eventually("b is pre-warmed", || r.seen.prewarms() == [1]).await;
    eventually("the model is free", || {
        r.host.local_hub().gate_view("tiny").holder.is_none()
    })
    .await;
    // Its prompt is in the cache now, and this epoch was warmed: not again.
    r.host.focus(&b.id);
    say(&a, "again");
    r.status(&a.id, SessionStatus::Finished).await;
    r.host.focus(&b.id);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(r.seen.prewarms(), [1], "once per epoch");

    // While another session's turn has the model, nothing is warmed.
    r.log.clear();
    let a2 = r.host.engine(&a.id).unwrap();
    a2.send(Op::UserMessage {
        text: "third".into(),
    });
    r.wait_for(|e| matches!(e, AppEvent::Queue { holder: Some(h), .. } if *h == a.id))
        .await;
    r.host.focus(&c.id);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(r.seen.prewarms(), [1], "never while a has the model");
    r.status(&a.id, SessionStatus::Finished).await;
    r.host.focus(&c.id);
    eventually("c is pre-warmed", || r.seen.prewarms() == [1, 2]).await;
    assert_eq!(r.seen.most.load(Ordering::SeqCst), 1);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_session_nobody_views_hibernates_and_resumes_as_it_was() {
    let mut r = rig(
        "sleep",
        Duration::from_millis(10),
        Duration::from_secs(20),
        Some(Duration::from_millis(300)),
        |_| {
            vec![
                MockReply::text("first answer"),
                MockReply::text("second answer"),
            ]
        },
    )
    .await;
    let a = r.open().await;
    r.host.set_viewed(&a.id, true);
    say(&a, "hello there");
    r.status(&a.id, SessionStatus::Finished).await;
    let (before, _) = a.engine.attach().await.unwrap();
    // Viewed: it stays.
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!r.host.is_hibernating(&a.id));

    // Nobody views it any more: it hibernates.
    r.host.set_viewed(&a.id, false);
    eventually("a hibernates", || r.host.is_hibernating(&a.id)).await;
    assert!(r.host.open_sessions().contains(&a.id), "still open");

    // Viewed again: the same transcript, and no reminder about a restart.
    let (_old, mut events) = a.engine.attach().await.unwrap();
    r.host.set_viewed(&a.id, true);
    let (after, _) = a.engine.attach().await.unwrap();
    assert!(!r.host.is_hibernating(&a.id));
    assert_eq!(after.session.id, a.id);
    assert_eq!(after.items, before.items);
    say(&a, "and again");
    r.status(&a.id, SessionStatus::Finished).await;
    let last = r.seen.requests.lock().unwrap().last().cloned().unwrap();
    assert!(last.2.contains("hello there") && last.2.contains("and again"));
    assert!(!last.2.contains("resumed after a restart"), "{}", last.2);
    // A receiver from before the hibernation follows the new engine.
    let saw_turn = tokio::time::timeout(PATIENCE, async {
        loop {
            match events.recv().await {
                Some(Event::TurnFinished { .. }) => return true,
                Some(_) => {}
                None => return false,
            }
        }
    })
    .await
    .unwrap();
    assert!(saw_turn);
    assert!(
        !r.log
            .iter()
            .any(|e| matches!(e, AppEvent::SessionClosed { .. })),
        "hibernation is not a close"
    );
    r.host.shutdown().await;
}
