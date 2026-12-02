//! One app per user: a second `low-app` (or `low app`, or `/app` in a terminal) hands its
//! request to the app that runs, which adopts the local server handed over, knows the
//! folder as a project and passes the request to its model. The host's servers come from a
//! fake starter; nothing outside a temporary `LOW_HOME` is touched. Run with
//! `cargo test -p low-app --no-default-features`.

use low_app::bus::{Bus, Inbound};
use low_app::fx_ipc::{self, Raise, Started};
use low_core::config::{Config, Paths};
use low_core::host::{Host, HostConfig};
use low_core::local::{LocalSetupError, LocalTarget};
use low_core::local_hub::{LoadProgress, Starter};
use low_core::secrets::MemoryKeyStore;
use low_local::server::ServerRecord;
use low_providers::CancellationToken;
use low_types::{ExternalRequest, LocalState, SessionId};
use low_view::app::{AppAction, Outcome};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// "Starts" a server by adopting one that runs already (`owned: false`, as when another
/// LOW process started it), and records each stop.
#[derive(Default)]
struct Fake {
    stopped: Mutex<Vec<String>>,
}

impl Starter for Fake {
    fn ensure<'a, 'b, 'c, 'd, 'e, 'f>(
        &'a self,
        _cfg: &'b Config,
        model: &'c str,
        _progress: &'d dyn LoadProgress,
        _cancel: &'e CancellationToken,
    ) -> Boxed<'f, Result<LocalTarget, LocalSetupError>>
    where
        'a: 'f,
        'b: 'f,
        'c: 'f,
        'd: 'f,
        'e: 'f,
        Self: 'f,
    {
        let model = model.to_string();
        Box::pin(async move {
            Ok(LocalTarget {
                record: ServerRecord {
                    model_id: model,
                    pid: std::process::id(),
                    port: 1,
                    api_key: String::new(),
                    base_url: "http://127.0.0.1:1/v1".into(),
                    model_path: Default::default(),
                    spec_hash: "fake".into(),
                    log: Default::default(),
                    started_unix: 0,
                    n_ctx: Some(4096),
                },
                owned: false,
                thinking: None,
                sampling: Default::default(),
                recurrent: false,
                read_tps: None,
            })
        })
    }

    fn stop<'a, 'b, 'f>(&'a self, model: &'b str) -> Boxed<'f, Result<bool, LocalSetupError>>
    where
        'a: 'f,
        'b: 'f,
        Self: 'f,
    {
        self.stopped.lock().unwrap().push(model.to_string());
        Box::pin(async { Ok(true) })
    }

    fn list(&self) -> Vec<ServerRecord> {
        Vec::new()
    }

    fn alive(&self, _record: &ServerRecord) -> bool {
        true
    }
}

struct Rig {
    home: PathBuf,
    paths: Paths,
    rt: tokio::runtime::Runtime,
    host: Host,
    fake: Arc<Fake>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn rig(tag: &str) -> Rig {
    // Short: a Unix socket path has a length limit.
    let home = std::env::temp_dir().join(format!("low-ai-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("project")).unwrap();
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let fake = Arc::new(Fake::default());
    let mut cfg = HostConfig::new(paths.clone());
    cfg.key_store = Some(Arc::new(MemoryKeyStore::new()));
    cfg.starter = Some(fake.clone());
    let (host, _events) = {
        let _guard = rt.enter();
        Host::start(cfg)
    };
    Rig {
        home,
        paths,
        rt,
        host,
        fake,
    }
}

/// The actions the bus carried, in order.
fn actions(rx: &std::sync::mpsc::Receiver<Inbound>) -> Vec<AppAction> {
    let mut out = Vec::new();
    while let Ok(m) = rx.recv_timeout(Duration::from_millis(200)) {
        if let Inbound::Action(a) = m {
            out.push(a);
        }
    }
    out
}

#[test]
fn a_second_app_hands_its_request_to_the_first_which_adopts_the_server() {
    let r = rig("fwd");
    let folder = low_types::fs::canonicalize(r.home.join("project")).unwrap();
    let started = Started {
        folder: Some(folder.clone()),
        resume: Some(SessionId("20261128-1200-handed".into())),
        owned_server: Some("tiny".into()),
        at: None,
    };
    // No app runs: the second one would start its own window.
    assert!(!fx_ipc::forward(&r.rt, &r.paths, &started));

    let (bus, rx) = Bus::new();
    let raise = Raise::default();
    let listener = fx_ipc::listen(
        r.rt.handle(),
        &r.paths,
        r.host.clone(),
        bus.clone(),
        raise.clone(),
    )
    .expect("the first app listens");
    assert!(
        fx_ipc::listen(
            r.rt.handle(),
            &r.paths,
            r.host.clone(),
            bus,
            Raise::default()
        )
        .is_none(),
        "a second listener is refused"
    );

    assert!(
        fx_ipc::forward(&r.rt, &r.paths, &started),
        "the first app answers"
    );
    let got = actions(&rx);
    assert_eq!(got.len(), 2, "{got:?}");
    match &got[0] {
        AppAction::Done(Outcome::Projects(list)) => {
            assert!(list.iter().any(|p| p.path == folder), "{list:?}");
        }
        other => panic!("first the projects, not {other:?}"),
    }
    match &got[1] {
        AppAction::External(ExternalRequest::Open {
            project,
            session,
            owned_server,
            ..
        }) => {
            assert_eq!(project.as_deref(), Some(folder.as_path()));
            assert_eq!(
                session.as_ref().map(|s| s.0.as_str()),
                Some("20261128-1200-handed")
            );
            assert_eq!(owned_server.as_deref(), Some("tiny"));
        }
        other => panic!("then the request, not {other:?}"),
    }
    assert!(raise.take(), "the window comes to the front");
    assert!(!raise.take());

    // The handed-over server is this app's now: ready without a new start, and stopped
    // when the app ends. A server it merely uses is left running.
    let hub = r.host.local_hub().clone();
    let cancel = CancellationToken::new();
    for model in ["tiny", "other"] {
        r.rt.block_on(hub.ensure(model, &cancel)).unwrap();
    }
    assert!(matches!(
        hub.state("tiny"),
        LocalState::Ready { owned: true, .. }
    ));
    assert!(matches!(
        hub.state("other"),
        LocalState::Ready { owned: false, .. }
    ));
    r.rt.block_on(r.host.shutdown());
    assert_eq!(*r.fake.stopped.lock().unwrap(), ["tiny"]);

    drop(listener);
    assert!(!fx_ipc::forward(&r.rt, &r.paths, &Started::default()));
}

#[test]
fn a_plain_start_asks_for_focus_and_a_missing_folder_is_refused() {
    let r = rig("focus");
    assert_eq!(Started::default().message(), low_core::ipc::IpcMsg::Focus);
    let (bus, rx) = Bus::new();
    let raise = Raise::default();
    let _l = fx_ipc::listen(r.rt.handle(), &r.paths, r.host.clone(), bus, raise.clone()).unwrap();
    assert!(fx_ipc::forward(&r.rt, &r.paths, &Started::default()));
    let got = actions(&rx);
    assert!(
        matches!(
            got.as_slice(),
            [AppAction::External(ExternalRequest::Focus)]
        ),
        "{got:?}"
    );
    assert!(raise.take());

    // A folder that does not exist: the app says so, and nothing reaches the model.
    let reply =
        r.rt.block_on(low_core::ipc::send(
            &r.paths,
            &low_core::ipc::IpcMsg::open(Some(r.home.join("gone")), None, None),
        ))
        .unwrap();
    assert!(!reply.ok);
    assert_eq!(reply.app, "low-app");
    assert!(reply.error.unwrap().contains("gone"));
    assert!(actions(&rx).is_empty());
    // A hello is answered and changes nothing.
    let hello =
        r.rt.block_on(low_core::ipc::send(
            &r.paths,
            &low_core::ipc::IpcMsg::Hello { v: 1 },
        ))
        .unwrap();
    assert!(hello.ok && hello.pid == std::process::id());
    assert!(actions(&rx).is_empty());
}
