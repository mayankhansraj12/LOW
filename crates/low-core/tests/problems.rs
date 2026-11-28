//! A session's problems as the host's model source finds them: a local model whose server
//! could not be loaded (with its log's last lines), llama.cpp missing, not enough memory
//! (with the remedies), and a model that stops while it answers, which is a crash unless
//! the user stopped it. The hub's starter is a fake; no server runs.

use low_core::config::{Config, Paths};
use low_core::host::{Host, HostConfig, SessionHandle};
use low_core::local::{self, LocalSetupError, LocalTarget};
use low_core::local_hub::{LoadProgress, Starter};
use low_core::models::Machine;
use low_core::secrets::MemoryKeyStore;
use low_core::wiring::{ModelRequest, Target};
use low_local::server::ServerRecord;
use low_providers::mock::{MockProvider, MockReply};
use low_providers::{
    CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
};
use low_types::{
    Event, MemoryRemedy, ModelInfo, Op, OpenSession, ProviderKind, SessionProblem, StopReason,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

const PATIENCE: Duration = Duration::from_secs(10);

/// "Starts" `tiny` at once, after failing with the errors it holds, in order.
struct Flaky {
    fail: Mutex<Vec<LocalSetupError>>,
}

#[async_trait::async_trait]
impl Starter for Flaky {
    async fn ensure(
        &self,
        cfg: &Config,
        model: &str,
        _progress: &dyn LoadProgress,
        _cancel: &CancellationToken,
    ) -> Result<LocalTarget, LocalSetupError> {
        let next = {
            let mut f = self.fail.lock().unwrap();
            (!f.is_empty()).then(|| f.remove(0))
        };
        if let Some(e) = next {
            return Err(e);
        }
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

/// A local model's answers: `stops` of them break off as a stopped server's do, each when
/// `go` is told; the rest answer as `inner` does.
struct Breaking {
    inner: MockProvider,
    stops: Mutex<Vec<bool>>,
    go: Arc<Notify>,
}

#[async_trait::async_trait]
impl Provider for Breaking {
    fn id(&self) -> &str {
        "local"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::LlamaServer
    }
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(Vec::new())
    }
    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let stop = {
            let mut s = self.stops.lock().unwrap();
            !s.is_empty() && s.remove(0)
        };
        if stop {
            self.go.notified().await;
            return Err(ProviderError::Other(local::STOPPED.into()));
        }
        self.inner.stream(req, cancel).await
    }
    fn cache_profile(&self) -> CacheProfile {
        self.inner.cache_profile()
    }
}

struct Rig {
    home: PathBuf,
    host: Host,
    session: SessionHandle,
    events: mpsc::UnboundedReceiver<Event>,
    go: Arc<Notify>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// A host whose sessions use `local/tiny` (at `model`), started by a starter that first
/// fails with `fail`; the model's answers break off at the `stops` that are true.
async fn rig(
    tag: &str,
    model: &str,
    fail: Vec<LocalSetupError>,
    stops: Vec<bool>,
    before: impl FnOnce(&Paths),
) -> Rig {
    let home = std::env::temp_dir().join(format!("low-problems-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("config")).unwrap();
    std::fs::write(
        home.join("config/config.toml"),
        format!(
            "default_model = \"local/tiny\"\n\n[local]\ngpu_headroom_mib = 0\n\n[[local.models]]\nid = \"tiny\"\npath = \"{model}\"\nctx = 32768\nkv = \"f16\"\n"
        ),
    )
    .unwrap();
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    before(&paths);
    let go = Arc::new(Notify::new());
    let provider = Arc::new(Breaking {
        inner: MockProvider::new((0..4).map(|i| MockReply::text(format!("answer {i}")))),
        stops: Mutex::new(stops),
        go: go.clone(),
    });
    let mut cfg = HostConfig::new(paths.clone());
    cfg.key_store = Some(Arc::new(MemoryKeyStore::new()));
    cfg.machine = Some(Machine {
        free_mib: 2_000,
        about: "test".into(),
    });
    cfg.starter = Some(Arc::new(Flaky {
        fail: Mutex::new(fail),
    }));
    cfg.targets = Some(Arc::new(move |_req: &ModelRequest| {
        Ok(Target {
            provider: provider.clone(),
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
    let (host, _rx) = Host::start(cfg);
    let dir = home.join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    let project = host.add_project(&dir).unwrap().id;
    let session = host
        .open(OpenSession::New {
            project,
            model: None,
        })
        .await
        .unwrap();
    let (_, events) = session.engine.attach().await.unwrap();
    Rig {
        home,
        host,
        session,
        events,
        go,
    }
}

impl Rig {
    /// Send `text`, and return the problems said until its turn ended, and how it ended.
    async fn turn(&mut self, text: &str) -> (Vec<Option<SessionProblem>>, StopReason) {
        self.session
            .engine
            .send(Op::UserMessage { text: text.into() });
        let (events, problems) = (&mut self.events, &mut Vec::new());
        let reason = tokio::time::timeout(PATIENCE, async {
            loop {
                match events.recv().await.expect("the session stopped") {
                    Event::Problem(p) => problems.push(p),
                    Event::TurnFinished { reason, .. } => return reason,
                    _ => {}
                }
            }
        })
        .await
        .expect("timed out");
        (std::mem::take(problems), reason)
    }

    async fn problem(&self) -> Option<SessionProblem> {
        self.session.engine.attach().await.unwrap().0.problem
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_load_that_fails_shows_the_servers_last_log_lines_until_it_loads() {
    let mut r = rig(
        "load-failed",
        "/models/tiny.gguf",
        vec![LocalSetupError::Msg(
            "llama-server exited (exit status: 1)".into(),
        )],
        Vec::new(),
        |paths| {
            std::fs::create_dir_all(paths.logs_dir()).unwrap();
            std::fs::write(
                paths.logs_dir().join("server-tiny-1795771200.log"),
                "llama_model_loader: loaded meta data\nllama_model_load: error loading model\n",
            )
            .unwrap();
        },
    )
    .await;
    let (problems, _) = r.turn("hello").await;
    let failed = SessionProblem::LoadFailed {
        model: "tiny".into(),
        log_tail: vec![
            "llama_model_loader: loaded meta data".into(),
            "llama_model_load: error loading model".into(),
        ],
    };
    assert_eq!(problems, [Some(failed.clone())]);
    assert_eq!(r.problem().await, Some(failed));
    assert_eq!(
        r.host.server_log("tiny", 1),
        ["llama_model_load: error loading model"]
    );
    // Try again: it loads, and the banner goes.
    let (problems, reason) = r.turn("again").await;
    assert_eq!(problems, [None]);
    assert_eq!(reason, StopReason::EndTurn);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn llama_cpp_missing_is_its_own_problem() {
    let mut r = rig(
        "llama-missing",
        "/models/tiny.gguf",
        vec![LocalSetupError::Msg(
            "llama-server not found: set `local.server_binary` in config.toml".into(),
        )],
        Vec::new(),
        |_| {},
    )
    .await;
    let (problems, _) = r.turn("hello").await;
    assert_eq!(problems, [Some(SessionProblem::LlamaMissing)]);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn not_enough_memory_says_what_it_needs_and_how_to_make_it_fit() {
    let home = std::env::temp_dir().join(format!("low-problems-gguf-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let model = home.join("big.gguf");
    {
        use low_local::gguf::builder::{Builder, V};
        let data = Builder::new()
            .kv("general.architecture", V::Str("llama".into()))
            .kv("llama.block_count", V::U32(64))
            .kv("llama.context_length", V::U32(131_072))
            .kv("llama.embedding_length", V::U32(8192))
            .kv("llama.attention.head_count", V::U32(64))
            .kv("llama.attention.head_count_kv", V::U32(8))
            .kv("tokenizer.ggml.tokens", V::ArrStr(vec!["a".into()]))
            .tensor("token_embd.weight", &[8192, 1], 0, 4096)
            .build();
        std::fs::write(&model, data).unwrap();
    }
    let mut r = rig(
        "no-memory",
        &model.display().to_string(),
        vec![LocalSetupError::NoFit(
            "tiny does not fit on this machine.".into(),
        )],
        Vec::new(),
        |_| {},
    )
    .await;
    let (problems, _) = r.turn("hello").await;
    let Some(Some(SessionProblem::NoMemory {
        model: id,
        needed_mb,
        available_mb,
        remedies,
    })) = problems.first().cloned()
    else {
        panic!("{problems:?}");
    };
    assert_eq!((id.as_str(), available_mb), ("tiny", 2_000));
    assert!(needed_mb > available_mb);
    assert!(
        matches!(remedies[0], MemoryRemedy::Context { .. }),
        "{remedies:?}"
    );
    assert_eq!(remedies.last(), Some(&MemoryRemedy::CloseApps));
    let _ = std::fs::remove_dir_all(&home);
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_model_stopped_while_it_answers_crashed_unless_the_user_stopped_it() {
    let mut r = rig(
        "stopped",
        "/models/tiny.gguf",
        Vec::new(),
        vec![false, true, true],
        |_| {},
    )
    .await;
    let (problems, _) = r.turn("first").await;
    assert!(problems.is_empty());

    // The user presses Stop while it answers: no banner.
    let engine = r.session.engine.clone();
    engine.send(Op::UserMessage {
        text: "second".into(),
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    r.host.stop_local("tiny").await.unwrap();
    r.go.notify_one();
    let (problems, reason) = tokio::time::timeout(PATIENCE, async {
        let mut problems = Vec::new();
        loop {
            match r.events.recv().await.unwrap() {
                Event::Problem(p) => problems.push(p),
                Event::TurnFinished { reason, .. } => return (problems, reason),
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    assert!(matches!(reason, StopReason::Other { detail } if detail == local::STOPPED));

    // It loads again, and its server goes away while it answers: a crash.
    let go = r.go.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        go.notify_one();
    });
    let (problems, _) = r.turn("third").await;
    assert!(
        matches!(
            problems.last(),
            Some(Some(SessionProblem::ModelStopped { model, .. })) if model == "tiny"
        ),
        "{problems:?}"
    );
    r.host.shutdown().await;
}
