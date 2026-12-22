//! The host and its local models hub: a local model's server starts on the first turn
//! that needs it (never on open, resume or listing), is shared by the sessions that use it,
//! and stops on Stop, after its last session closed, when idle and at shutdown.
//!
//! The starter is a fake that counts starts and "runs" a small HTTP server answering as
//! llama-server would; it writes the server record a real start writes, so the model
//! overview sees the server too. No llama-server runs.

use low_core::config::{Config, Paths};
use low_core::host::{Host, HostConfig};
use low_core::local::{self, LocalSetupError, LocalTarget};
use low_core::local_hub::{HubTimes, LoadProgress, LocalState, Starter};
use low_core::secrets::MemoryKeyStore;
use low_local::server::ServerRecord;
use low_providers::CancellationToken;
use low_types::overview::MemoryPlan;
use low_types::{AppEvent, ModelRef, Op, OpenSession, ServerEvent, SessionId, SessionStatus};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

/// How long a test waits for any one thing.
const PATIENCE: Duration = Duration::from_secs(10);

/// A server that answers as llama-server does: every chat request with "hello", after
/// `delay` milliseconds.
async fn fake_llama(delay: Arc<AtomicU64>) -> u16 {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = l.accept().await else {
                return;
            };
            let delay = delay.clone();
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = [0u8; 8192];
                let head_end = loop {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n]);
                    if let Some(i) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                };
                let head = String::from_utf8_lossy(&req[..head_end]).to_ascii_lowercase();
                let len: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while req.len() < head_end + len {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    req.extend_from_slice(&buf[..n]);
                }
                let (kind, body) = if head.contains("/chat/completions") {
                    tokio::time::sleep(Duration::from_millis(delay.load(Ordering::SeqCst))).await;
                    let chunks = [
                        r#"{"choices":[{"index":0,"delta":{"content":"hello"},"finish_reason":null}]}"#,
                        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"timings":{"cache_n":0,"prompt_n":10,"prompt_ms":5.0,"predicted_n":1,"predicted_ms":5.0}}"#,
                        "[DONE]",
                    ];
                    let body: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
                    ("text/event-stream", body)
                } else {
                    (
                        "application/json",
                        r#"{"default_generation_settings":{"n_ctx":4096}}"#.to_string(),
                    )
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    port
}

/// Starts "servers" on the fake llama-server, counting what it is asked.
struct Fake {
    paths: Paths,
    port: u16,
    starts: AtomicUsize,
    stops: AtomicUsize,
    cancelled: AtomicUsize,
    /// How long a start takes.
    load: Mutex<Duration>,
    /// Starts fail with this.
    fail: Mutex<Option<String>>,
}

impl Fake {
    fn record_path(&self, model: &str) -> PathBuf {
        self.paths.servers_dir().join(format!("{model}.json"))
    }

    fn starts(&self) -> usize {
        self.starts.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl Starter for Fake {
    async fn ensure(
        &self,
        cfg: &Config,
        model: &str,
        progress: &dyn LoadProgress,
        cancel: &CancellationToken,
    ) -> Result<LocalTarget, LocalSetupError> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        local::resolve_model(cfg, model)?;
        progress.plan(MemoryPlan {
            weights_mib: 1940,
            kv_mib: 576,
            compute_mib: 433,
            budget_mib: 4437,
            ctx: 4096,
            kv: "f16".into(),
        });
        progress.event(ServerEvent::Loading {
            model: model.into(),
        });
        progress.event(ServerEvent::Projection {
            needed_mib: 2949,
            free_mib: 5461,
        });
        // As a real start reports them: the breakdown, then the stage reached.
        progress.parts(low_types::LoadParts {
            weights_mib: 1940,
            kv_mib: 576,
            compute_mib: 433,
        });
        progress.event(ServerEvent::Stage {
            stage: low_types::LoadStage::Weights,
            progress: Some(0.4),
            eta_ms: Some(3_000),
        });
        let load = *self.load.lock().unwrap();
        tokio::select! {
            _ = tokio::time::sleep(load) => {}
            _ = cancel.cancelled() => {
                self.cancelled.fetch_add(1, Ordering::SeqCst);
                return Err(LocalSetupError::Cancelled);
            }
        }
        if let Some(m) = self.fail.lock().unwrap().clone() {
            progress.event(ServerEvent::Exited { code: Some(1) });
            return Err(LocalSetupError::Msg(m));
        }
        let rec = ServerRecord {
            model_id: model.into(),
            pid: std::process::id(),
            port: self.port,
            api_key: "key".into(),
            base_url: format!("http://127.0.0.1:{}/v1", self.port),
            model_path: "/models/tiny.gguf".into(),
            spec_hash: "fake".into(),
            log: self.paths.logs_dir().join("fake.log"),
            started_unix: 1,
            n_ctx: Some(4096),
        };
        std::fs::create_dir_all(self.paths.servers_dir()).unwrap();
        std::fs::write(
            self.record_path(model),
            serde_json::to_string(&rec).unwrap(),
        )
        .unwrap();
        Ok(local::target_of(cfg, rec, true, None))
    }

    async fn stop(&self, model: &str) -> Result<bool, LocalSetupError> {
        let was = std::fs::remove_file(self.record_path(model)).is_ok();
        if was {
            self.stops.fetch_add(1, Ordering::SeqCst);
        }
        Ok(was)
    }

    fn list(&self) -> Vec<ServerRecord> {
        local::manager(&self.paths).list()
    }

    fn alive(&self, record: &ServerRecord) -> bool {
        self.record_path(&record.model_id).is_file()
    }
}

struct Rig {
    home: PathBuf,
    host: Host,
    rx: mpsc::UnboundedReceiver<AppEvent>,
    fake: Arc<Fake>,
    project: low_types::ProjectId,
    /// The fake server's answer delay, in milliseconds.
    delay: Arc<AtomicU64>,
    /// Every event `wait_for` went past, in order.
    seen: Vec<AppEvent>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

async fn rig(tag: &str, extra_config: &str, times: HubTimes) -> Rig {
    let home = std::env::temp_dir().join(format!("low-local-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("config")).unwrap();
    std::fs::write(
        home.join("config/config.toml"),
        format!(
            "default_model = \"local/tiny\"\n{extra_config}\n\
             [[local.models]]\nid = \"tiny\"\npath = \"/models/tiny.gguf\"\nread_tps = 400.0\n\n\
             [[local.models]]\nid = \"other\"\npath = \"/models/other.gguf\"\n"
        ),
    )
    .unwrap();
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    let delay = Arc::new(AtomicU64::new(0));
    let port = fake_llama(delay.clone()).await;
    let fake = Arc::new(Fake {
        paths: paths.clone(),
        port,
        starts: AtomicUsize::new(0),
        stops: AtomicUsize::new(0),
        cancelled: AtomicUsize::new(0),
        load: Mutex::new(Duration::from_millis(50)),
        fail: Mutex::new(None),
    });
    let mut cfg = HostConfig::new(paths);
    cfg.key_store = Some(Arc::new(MemoryKeyStore::new()));
    cfg.starter = Some(fake.clone());
    cfg.hub_times = Some(times);
    let (host, rx) = Host::start(cfg);
    let dir = home.join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    let project = host.add_project(&dir).unwrap().id;
    Rig {
        home,
        host,
        rx,
        fake,
        project,
        delay,
        seen: Vec::new(),
    }
}

fn quick() -> HubTimes {
    HubTimes {
        grace: Duration::from_secs(30),
        idle: Some(Duration::from_secs(600)),
        ..HubTimes::default()
    }
}

impl Rig {
    async fn open(&self, model: Option<&str>) -> low_core::host::SessionHandle {
        self.host
            .open(OpenSession::New {
                profile: None,
                project: self.project.clone(),
                model: model.map(str::to_string),
            })
            .await
            .unwrap()
    }

    async fn wait_for(&mut self, mut f: impl FnMut(&AppEvent) -> bool) -> AppEvent {
        let seen = &mut self.seen;
        let rx = &mut self.rx;
        tokio::time::timeout(PATIENCE, async {
            loop {
                let e = rx.recv().await.expect("the host stopped");
                seen.push(e.clone());
                if f(&e) {
                    return e;
                }
            }
        })
        .await
        .expect("timed out")
    }

    /// Send a message and wait until its turn ends; the statuses' words on the way.
    async fn turn(&mut self, id: &SessionId, text: &str) -> (SessionStatus, Option<String>) {
        self.host.engine(id).unwrap().send(Op::user(text));
        let id = id.clone();
        match self
            .wait_for(|e| {
                matches!(e, AppEvent::Status { id: i, status, .. }
                    if *i == id && matches!(status, SessionStatus::Finished | SessionStatus::Failed))
            })
            .await
        {
            AppEvent::Status { status, detail, .. } => (status, detail),
            _ => unreachable!(),
        }
    }

    fn state(&self, model: &str) -> LocalState {
        self.host.local_hub().state(model)
    }

    /// The server states the host announced, in order, from what is queued now.
    fn servers_said(&mut self) -> Vec<(String, LocalState)> {
        let mut all = std::mem::take(&mut self.seen);
        while let Ok(e) = self.rx.try_recv() {
            all.push(e);
        }
        let mut out = Vec::new();
        for e in all {
            if let AppEvent::Server { model, state } = e {
                out.push((model, state));
            }
        }
        out
    }
}

async fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let until = tokio::time::Instant::now() + PATIENCE;
    while !f() {
        assert!(tokio::time::Instant::now() < until, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opening_and_resuming_start_no_server_and_the_first_turn_starts_it_once() {
    let mut r = rig("open", "", quick()).await;
    let s = r.open(None).await;
    assert_eq!(s.model, "local/tiny");
    let s2 = r.open(Some("local/tiny")).await;
    assert_eq!(r.fake.starts(), 0, "opening starts nothing");
    let rows = r.host.model_rows();
    let tiny = rows.iter().find(|m| m.id == "local/tiny").unwrap();
    assert_eq!(tiny.state, Some(LocalState::Stopped));
    assert_eq!(tiny.read_tps, Some(400.0));
    assert_eq!(r.fake.starts(), 0, "listing starts nothing");
    let snap = s.engine.attach().await.unwrap().0;
    assert!(snap.server.is_none(), "no server until it is needed");

    let (status, _) = r.turn(&s.id, "hi").await;
    assert_eq!(status, SessionStatus::Finished);
    assert_eq!(r.fake.starts(), 1);
    let said = r.servers_said();
    let states: Vec<&LocalState> = said.iter().map(|(_, s)| s).collect();
    assert!(
        matches!(
            states.as_slice(),
            [
                LocalState::Loading { .. },
                ..,
                LocalState::Ready {
                    owned: true,
                    ctx: 4096,
                    ..
                }
            ]
        ),
        "{said:?}"
    );
    assert!(said.iter().all(|(m, _)| m == "tiny"));
    let (status, _) = r.turn(&s2.id, "and you").await;
    assert_eq!(status, SessionStatus::Finished);
    assert_eq!(r.fake.starts(), 1, "the other session uses the same server");
    let usage = r.host.local_hub().usage("tiny");
    assert_eq!(usage.sessions, [s.id.clone(), s2.id.clone()]);

    // Stopped, then the session closed and resumed: no start until its next turn.
    assert!(r.host.stop_local("tiny").await.unwrap());
    assert_eq!(r.state("tiny"), LocalState::Stopped);
    r.host.close(&s.id);
    let back = r
        .host
        .open(OpenSession::Resume {
            project: r.project.clone(),
            id: s.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(back.id, s.id);
    assert_eq!(r.fake.starts(), 1, "resuming starts nothing");
    let (status, _) = r.turn(&s.id, "again").await;
    assert_eq!(status, SessionStatus::Finished);
    assert_eq!(r.fake.starts(), 2, "stopped, then a turn: started again");
    r.host.shutdown().await;
    assert_eq!(
        r.state("tiny"),
        LocalState::Stopped,
        "an owned server stops at shutdown"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_opens_on_another_model_when_its_local_one_is_gone() {
    let mut r = rig("gone", "", quick()).await;
    let s = r.open(Some("local/other")).await;
    assert_eq!(r.turn(&s.id, "hi").await.0, SessionStatus::Finished);
    r.host.close(&s.id);
    s.engine.closed().await;
    // `other` leaves the settings.
    let file = r.home.join("config/config.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let at = text.find("[[local.models]]\nid = \"other\"").unwrap();
    std::fs::write(&file, &text[..at]).unwrap();
    r.host.reload_config().unwrap();

    let back = r
        .host
        .open(OpenSession::Resume {
            project: r.project.clone(),
            id: s.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(
        (back.id.clone(), back.model.as_str()),
        (s.id.clone(), "local/tiny")
    );
    // Every window that shows it is told, until it goes on.
    for _ in 0..2 {
        let (snap, mut rx) = back.engine.attach().await.unwrap();
        assert!(!snap.items.is_empty(), "the conversation is there");
        let low_types::Event::Notice { text, .. } = rx.recv().await.unwrap() else {
            panic!("no notice")
        };
        assert!(
            text.contains("local/other") && text.contains("local/tiny"),
            "{text}"
        );
    }
    assert_eq!(r.turn(&s.id, "again").await.0, SessionStatus::Finished);
    let users = r.host.local_hub().usage("tiny").sessions;
    assert_eq!(users, std::slice::from_ref(&s.id));
    r.host.shutdown().await;
}

#[test]
fn a_stand_in_is_local_first_and_says_when_it_is_not() {
    use low_core::host_models::stand_in;
    let cfg = |default: &str, local: &str| -> low_core::config::Config {
        toml::from_str(&format!("default_model = \"{default}\"\n{local}")).unwrap()
    };
    let one = "[[local.models]]\nid = \"here\"\npath = \"/models/here.gguf\"\n";
    let cloud = "anthropic/claude-opus-5-5";
    let to = |c: &low_core::config::Config, m: &str| stand_in(c, m).map(|s| s.model);
    assert_eq!(to(&cfg(cloud, one), "local/here"), None, "still configured");
    assert_eq!(to(&cfg(cloud, one), cloud), None, "not a local model");
    // A cloud default waits behind a local model; a default that is gone too is skipped.
    assert_eq!(
        to(&cfg(cloud, one), "local/gone").as_deref(),
        Some("local/here")
    );
    assert_eq!(
        to(&cfg("local/gone", one), "local/gone").as_deref(),
        Some("local/here")
    );
    assert_eq!(
        to(&cfg("local/gone", ""), "local/gone"),
        None,
        "nothing to open on"
    );
    let s = stand_in(&cfg(cloud, ""), "local/gone").unwrap();
    assert_eq!(s.model, cloud);
    assert!(
        s.note.contains("does not run on this computer"),
        "{}",
        s.note
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_sessions_that_send_at_once_share_one_load() {
    let mut r = rig("share", "", quick()).await;
    *r.fake.load.lock().unwrap() = Duration::from_millis(400);
    let a = r.open(None).await;
    let b = r.open(None).await;
    a.engine.send(Op::user("one"));
    b.engine.send(Op::user("two"));
    let mut done = 0;
    while done < 2 {
        if let AppEvent::Status { status, .. } = r
            .wait_for(|e| {
                matches!(
                    e,
                    AppEvent::Status {
                        status: SessionStatus::Finished,
                        ..
                    }
                )
            })
            .await
        {
            assert_eq!(status, SessionStatus::Finished);
            done += 1;
        }
    }
    assert_eq!(r.fake.starts(), 1);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_load_ends_the_turn_with_the_hubs_message() {
    let mut r = rig("fail", "", quick()).await;
    *r.fake.fail.lock().unwrap() = Some("llama-server exited before it was ready (code 1)".into());
    let s = r.open(None).await;
    let (status, detail) = r.turn(&s.id, "hi").await;
    assert_eq!(status, SessionStatus::Failed);
    assert!(
        detail
            .as_deref()
            .unwrap_or("")
            .contains("exited before it was ready"),
        "{detail:?}"
    );
    assert!(matches!(r.state("tiny"), LocalState::Failed { .. }));
    // The next turn tries again.
    *r.fake.fail.lock().unwrap() = None;
    let (status, _) = r.turn(&s.id, "again").await;
    assert_eq!(status, SessionStatus::Finished);
    assert_eq!(r.fake.starts(), 2);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_returns_once_the_load_started_and_stop_cancels_a_load() {
    let mut r = rig("run", "", quick()).await;
    *r.fake.load.lock().unwrap() = Duration::from_secs(30);
    r.host.run_local("tiny").await.unwrap();
    assert!(matches!(r.state("tiny"), LocalState::Loading { .. }));
    assert!(
        r.host.run_local("nonesuch").await.is_err(),
        "not in config.toml"
    );
    r.wait_for(|e| {
        matches!(
            e,
            AppEvent::Server {
                state: LocalState::Loading {
                    needed_mib: Some(2949),
                    budget_mib: Some(4437),
                    ..
                },
                ..
            }
        )
    })
    .await;
    let started = tokio::time::Instant::now();
    assert!(
        r.host.stop_local("tiny").await.unwrap(),
        "a load was stopped"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(r.fake.cancelled.load(Ordering::SeqCst), 1);
    assert_eq!(r.state("tiny"), LocalState::Stopped);
    r.wait_for(|e| {
        matches!(
            e,
            AppEvent::Server {
                state: LocalState::Stopped,
                ..
            }
        )
    })
    .await;
    assert!(!r.host.stop_local("tiny").await.unwrap(), "not running");

    *r.fake.load.lock().unwrap() = Duration::from_millis(10);
    r.host.run_local("tiny").await.unwrap();
    r.wait_for(|e| {
        matches!(
            e,
            AppEvent::Server {
                state: LocalState::Ready { .. },
                ..
            }
        )
    })
    .await;
    assert_eq!(r.fake.starts(), 2);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_answering_when_its_model_is_stopped_ends_its_turn_and_the_next_reloads() {
    let mut r = rig("stop-answer", "", quick()).await;
    let s = r.open(None).await;
    r.delay.store(5_000, Ordering::SeqCst);
    s.engine.send(Op::user("hi"));
    r.wait_for(|e| {
        matches!(
            e,
            AppEvent::Server {
                state: LocalState::Ready { .. },
                ..
            }
        )
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(r.host.stop_local("tiny").await.unwrap());
    let id = s.id.clone();
    let e = r
        .wait_for(|e| matches!(e, AppEvent::Status { id: i, status: SessionStatus::Failed, .. } if *i == id))
        .await;
    let AppEvent::Status { detail, .. } = e else {
        unreachable!()
    };
    assert_eq!(detail.as_deref(), Some(local::STOPPED));
    r.delay.store(0, Ordering::SeqCst);
    let (status, _) = r.turn(&s.id, "again").await;
    assert_eq!(status, SessionStatus::Finished);
    assert_eq!(r.fake.starts(), 2);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_the_last_session_stops_the_server_after_the_grace_period() {
    let times = HubTimes {
        grace: Duration::from_millis(400),
        idle: Some(Duration::from_secs(600)),
        ..HubTimes::default()
    };
    let mut r = rig("grace", "", times).await;
    let s = r.open(None).await;
    r.turn(&s.id, "hi").await;
    assert!(matches!(r.state("tiny"), LocalState::Ready { .. }));

    // Re-opened within the grace period: it stays.
    r.host.close(&s.id);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let again = r.open(None).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(
        matches!(r.state("tiny"), LocalState::Ready { .. }),
        "retained again"
    );

    r.host.close(&again.id);
    eventually("the server stops", || {
        r.state("tiny") == LocalState::Stopped
    })
    .await;
    assert_eq!(r.fake.stops.load(Ordering::SeqCst), 1);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_server_stops_but_not_during_a_turn() {
    let times = HubTimes {
        grace: Duration::from_secs(30),
        idle: Some(Duration::from_millis(400)),
        ..HubTimes::default()
    };
    let mut r = rig("idle", "", times).await;
    let s = r.open(None).await;
    // The answer takes longer than the idle time: the turn holds the model.
    r.delay.store(900, Ordering::SeqCst);
    let (status, _) = r.turn(&s.id, "hi").await;
    assert_eq!(status, SessionStatus::Finished);
    assert!(
        matches!(r.state("tiny"), LocalState::Ready { .. }),
        "not during the turn"
    );
    assert_eq!(r.fake.stops.load(Ordering::SeqCst), 0);
    eventually("the idle server stops", || {
        r.state("tiny") == LocalState::Stopped
    })
    .await;
    // The session is still open, and its next turn loads the model again.
    r.delay.store(0, Ordering::SeqCst);
    let (status, _) = r.turn(&s.id, "again").await;
    assert_eq!(status, SessionStatus::Finished);
    assert_eq!(r.fake.starts(), 2);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keep_alive_always_is_left_alone() {
    let times = HubTimes {
        grace: Duration::from_millis(100),
        idle: Some(Duration::from_millis(100)),
        ..HubTimes::default()
    };
    let mut r = rig("always", "[local]\nkeep_alive = \"always\"\n", times).await;
    let s = r.open(None).await;
    r.turn(&s.id, "hi").await;
    r.host.close(&s.id);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(matches!(r.state("tiny"), LocalState::Ready { .. }));
    r.host.shutdown().await;
    assert!(
        matches!(r.state("tiny"), LocalState::Ready { .. }),
        "left running"
    );
    assert_eq!(r.fake.stops.load(Ordering::SeqCst), 0);
    // Stop still works.
    assert!(r.host.stop_local("tiny").await.unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switching_frees_the_old_model_and_loads_the_new_one_on_the_next_turn() {
    let mut r = rig("switch", "", quick()).await;
    let s = r.open(None).await;
    r.turn(&s.id, "hi").await;
    assert!(matches!(r.state("tiny"), LocalState::Ready { .. }));
    s.engine.send(Op::SetModel {
        model: ModelRef::new("local", "other"),
    });
    eventually("the old model is stopped", || {
        r.state("tiny") == LocalState::Stopped
    })
    .await;
    assert_eq!(
        r.state("other"),
        LocalState::Stopped,
        "it loads on the next turn"
    );
    assert_eq!(
        r.host.local_hub().users("other"),
        std::slice::from_ref(&s.id)
    );
    assert!(r.host.local_hub().users("tiny").is_empty());
    let (status, _) = r.turn(&s.id, "and now").await;
    assert_eq!(status, SessionStatus::Finished);
    assert!(matches!(r.state("other"), LocalState::Ready { .. }));
    assert_eq!(r.fake.starts(), 2);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_overview_says_who_uses_a_running_server() {
    let mut r = rig("overview", "", quick()).await;
    let s = r.open(None).await;
    r.turn(&s.id, "hi").await;
    let machine = low_core::models::Machine {
        free_mib: 5461,
        about: "test".into(),
    };
    let devices = low_core::models::Devices::default();
    let o = r
        .host
        .models_overview(Some(&machine), &devices)
        .await
        .unwrap();
    let running = o
        .running
        .iter()
        .find(|x| x.model == "tiny")
        .expect("running");
    assert!(running.owned);
    assert_eq!(running.sessions, std::slice::from_ref(&s.id));
    assert_eq!(running.holder, None, "no turn now");
    assert_eq!(running.memory.as_ref().map(|m| m.budget_mib), Some(4437));
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_load_s_stage_share_time_left_and_parts_reach_the_apps() {
    let mut r = rig("stages", "", quick()).await;
    *r.fake.load.lock().unwrap() = Duration::from_secs(30);
    r.host.run_local("tiny").await.unwrap();
    r.wait_for(|e| {
        matches!(
            e,
            AppEvent::Server {
                state: LocalState::Loading {
                    stage: Some(low_types::LoadStage::Weights),
                    progress: Some(p),
                    eta_ms: Some(3_000),
                    parts: Some(low_types::LoadParts { weights_mib: 1940, kv_mib: 576, compute_mib: 433 }),
                    ..
                },
                ..
            } if (*p - 0.4).abs() < 1e-6
        )
    })
    .await;
    assert!(r.host.stop_local("tiny").await.unwrap());
    r.host.shutdown().await;
}

// ---------------------------------------------------------------------------------------
// `low` in a terminal: the session opens on its local model without starting it, and the
// first message loads it (through a hub of its own, as `/model` does).

struct Term {
    home: PathBuf,
    paths: Paths,
    cfg: Config,
    fake: Arc<Fake>,
    dir: PathBuf,
}

impl Drop for Term {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

async fn term_rig(tag: &str) -> Term {
    let home = std::env::temp_dir().join(format!("low-term-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("config")).unwrap();
    std::fs::write(
        home.join("config/config.toml"),
        "default_model = \"local/tiny\"\n\n[secrets]\nstore = \"file\"\n\n\
         [[local.models]]\nid = \"tiny\"\npath = \"/models/tiny.gguf\"\n\n\
         [[local.models]]\nid = \"other\"\npath = \"/models/other.gguf\"\n",
    )
    .unwrap();
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    let cfg = low_core::config::load_user(&paths).unwrap();
    let port = fake_llama(Arc::new(AtomicU64::new(0))).await;
    let fake = Arc::new(Fake {
        paths: paths.clone(),
        port,
        starts: AtomicUsize::new(0),
        stops: AtomicUsize::new(0),
        cancelled: AtomicUsize::new(0),
        load: Mutex::new(Duration::from_millis(50)),
        fail: Mutex::new(None),
    });
    let dir = home.join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    Term {
        home,
        paths,
        cfg,
        fake,
        dir,
    }
}

/// A session as `low` opens one in a terminal (`interactive::run`).
struct Opened {
    models: Arc<low_core::host_models::Standalone>,
    hub: Arc<low_core::local_hub::LocalHub>,
    engine: low_core::engine::EngineHandle,
    snap: low_types::Snapshot,
    events: mpsc::UnboundedReceiver<low_types::Event>,
}

async fn open_terminal(
    t: &Term,
    model: Option<&str>,
    resume: Option<low_core::session::LoadedSession>,
) -> Opened {
    use low_core::wiring;
    let (models, hub) =
        low_core::host_models::standalone_with(t.cfg.clone(), t.paths.clone(), t.fake.clone());
    let req = wiring::ModelRequest {
        model: model.map(str::to_string),
        ..Default::default()
    };
    let target = models.open(&req, &|_| {}).await.unwrap();
    let ec = wiring::engine_config(
        &wiring::SessionOptions::new(t.dir.clone()),
        &t.cfg,
        &t.paths,
        &target,
        resume,
    )
    .unwrap();
    let shared = wiring::Shared::new(&t.paths, low_core::secrets::Keys::new(&t.paths));
    let extras = low_core::engine::Extras {
        models: Some(models.clone()),
        local_events: Some(hub.subscribe()),
        ..wiring::extras(&ec, &shared)
    };
    let engine = low_core::engine::spawn_with(ec, extras);
    let (snap, events) = engine.attach().await.unwrap();
    let (_, follow) = engine.attach().await.unwrap();
    models.follow(snap.session.id.clone(), follow);
    Opened {
        models,
        hub,
        engine,
        snap,
        events,
    }
}

impl Opened {
    /// Send `text` and return the answer and the server events said until its turn ended.
    async fn turn(&mut self, text: &str) -> (String, Vec<ServerEvent>) {
        use low_types::Event;
        self.engine.send(Op::user(text));
        let events = &mut self.events;
        tokio::time::timeout(PATIENCE, async {
            let (mut answer, mut server) = (String::new(), Vec::new());
            loop {
                match events.recv().await.expect("the session stopped") {
                    Event::TextDelta { text, .. } => answer.push_str(&text),
                    Event::Server(e) => server.push(e),
                    Event::TurnFinished { .. } => return (answer, server),
                    _ => {}
                }
            }
        })
        .await
        .expect("timed out")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_terminal_opens_without_starting_its_local_model_and_the_first_message_loads_it() {
    let t = term_rig("open").await;
    let mut s = open_terminal(&t, None, None).await;
    assert_eq!(s.snap.model, ModelRef::new("local", "tiny"));
    assert!(s.snap.server.is_none(), "not loaded");
    assert_eq!(s.snap.place, Some(low_types::ModelPlace::Local));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(t.fake.starts(), 0, "opening starts nothing");
    assert_eq!(s.hub.state("tiny"), LocalState::Stopped);

    let (answer, server) = s.turn("hi").await;
    assert_eq!(answer, "hello");
    assert_eq!(t.fake.starts(), 1, "the first message started it");
    assert!(
        matches!(server.first(), Some(ServerEvent::Loading { .. })),
        "{server:?}"
    );
    assert!(
        server.iter().any(|e| matches!(
            e,
            ServerEvent::Stage {
                eta_ms: Some(3_000),
                ..
            }
        )),
        "the load's stage and time left reach the interface: {server:?}"
    );
    assert!(
        matches!(server.last(), Some(ServerEvent::Ready { ctx: 4096, .. })),
        "{server:?}"
    );
    let (answer, _) = s.turn("again").await;
    assert_eq!(answer, "hello");
    assert_eq!(t.fake.starts(), 1, "loaded once");

    // `/model` still moves it, and the other model loads on the next message.
    s.engine.send(Op::SetModel {
        model: ModelRef::new("local", "other"),
    });
    let (answer, _) = s.turn("and now").await;
    assert_eq!(answer, "hello");
    assert_eq!(t.fake.starts(), 2);
    assert!(matches!(s.hub.state("other"), LocalState::Ready { .. }));

    s.engine.send(Op::Shutdown);
    s.hub.shutdown().await;
    assert_eq!(s.hub.state("other"), LocalState::Stopped, "stopped at exit");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resumed_terminal_session_is_lazy_too_and_hands_its_server_to_the_app() {
    let t = term_rig("resume").await;
    let mut s = open_terminal(&t, Some("local/tiny"), None).await;
    assert_eq!(
        s.models.hand_over(),
        None,
        "nothing loaded: nothing to hand over"
    );
    let (answer, _) = s.turn("hi").await;
    assert_eq!(answer, "hello");
    let id = s.snap.session.id.clone();
    let cwd = PathBuf::from(&s.snap.session.cwd);
    s.engine.send(Op::Shutdown);
    s.engine.closed().await;
    s.hub.shutdown().await;
    assert_eq!(t.fake.starts(), 1);

    let log = t
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(&cwd))
        .join(format!("{}.jsonl", id.0));
    let loaded = low_core::session::load(&log).unwrap();
    // `low --resume` opens on the session's own model.
    let model = loaded.model.clone();
    let mut s = open_terminal(&t, Some(&model), Some(loaded)).await;
    assert_eq!(s.snap.session.id, id);
    assert!(s.snap.server.is_none());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(t.fake.starts(), 1, "resuming starts nothing");
    let (answer, _) = s.turn("back").await;
    assert_eq!(answer, "hello");
    assert_eq!(t.fake.starts(), 2);

    // `/app`: the loaded server goes with the session; the hub no longer stops it.
    assert_eq!(s.models.hand_over().as_deref(), Some("tiny"));
    s.engine.send(Op::Shutdown);
    s.hub.shutdown().await;
    assert_eq!(
        t.fake.stops.load(Ordering::SeqCst),
        1,
        "only the first run's"
    );
    assert!(
        matches!(s.hub.state("tiny"), LocalState::Ready { owned: false, .. }),
        "left running for the app"
    );
    let _ = t.fake.stop("tiny").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_runs_already_is_used_as_it_is() {
    let t = term_rig("running").await;
    // Another process started it: its record is there.
    let rec = ServerRecord {
        model_id: "tiny".into(),
        pid: std::process::id(),
        port: t.fake.port,
        api_key: "key".into(),
        base_url: format!("http://127.0.0.1:{}/v1", t.fake.port),
        model_path: "/models/tiny.gguf".into(),
        spec_hash: "fake".into(),
        log: t.paths.logs_dir().join("fake.log"),
        started_unix: 1,
        n_ctx: Some(4096),
    };
    std::fs::create_dir_all(t.paths.servers_dir()).unwrap();
    std::fs::write(
        t.fake.record_path("tiny"),
        serde_json::to_string(&rec).unwrap(),
    )
    .unwrap();
    let s = open_terminal(&t, None, None).await;
    assert!(
        s.snap
            .server
            .as_ref()
            .is_some_and(|s| s.ready && s.port == t.fake.port),
        "the session sees it ready: {:?}",
        s.snap.server
    );
    assert_eq!(t.fake.starts(), 0);
    assert!(matches!(
        s.hub.state("tiny"),
        LocalState::Ready { owned: false, .. }
    ));
    assert_eq!(s.models.hand_over(), None, "not ours to hand over");
    s.engine.send(Op::Shutdown);
    s.hub.shutdown().await;
    assert_eq!(t.fake.stops.load(Ordering::SeqCst), 0, "left alone");
}
