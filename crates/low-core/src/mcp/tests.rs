//! The MCP client against the fake server: stdio framing over an in-memory duplex, and
//! HTTP on 127.0.0.1, for modern, legacy and dual-era servers. No network, no process.

use super::era::{self, CallOpts, Era, Session};
use super::fake::{Fake, FakeEra, Reply};
use super::stdio::Stdio;
use super::*;
use crate::config::{Config, McpServer, Paths};
use crate::secrets::{Keys, MemoryKeyStore};
use crate::tools::{Profile, ToolError};
use low_types::{McpKeySource, McpState};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// A transport to `fake` over an in-memory duplex.
fn duplex(fake: &Arc<Fake>) -> Arc<Stdio> {
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let (our_r, our_w) = tokio::io::split(ours);
    let (their_r, their_w) = tokio::io::split(theirs);
    tokio::spawn(fake.clone().serve_lines(their_r, their_w));
    Stdio::over(our_r, our_w, Arc::new(|_| {}))
}

/// A probe of 100 ms instead of 5 s.
async fn connect(t: &Stdio) -> Result<era::Agreed, era::CallError> {
    era::connect_within(
        t,
        None,
        Duration::from_secs(30),
        Duration::from_millis(100),
        &CancellationToken::new(),
    )
    .await
}

#[tokio::test]
async fn stdio_finds_modern_legacy_and_dual_era_servers() {
    for (era_of, want) in [
        (FakeEra::Modern, Era::Modern),
        (FakeEra::Legacy, Era::Legacy),
        (FakeEra::Dual, Era::Modern),
    ] {
        let fake = Arc::new(Fake::new(era_of));
        let t = duplex(&fake);
        let a = connect(&t).await.unwrap();
        assert_eq!(a.era, want, "{era_of:?}");
        let s = Session { agreed: a };
        let r = s
            .call(
                t.as_ref(),
                "tools/call",
                json!({"name":"echo","arguments":{"text":"hi"}}),
                CallOpts::within(Duration::from_secs(5)),
            )
            .await
            .unwrap();
        assert_eq!(r["content"][0]["text"], "echo: hi");
        let seen = fake.seen();
        let call = seen.iter().find(|s| s.method() == "tools/call").unwrap();
        match want {
            Era::Modern => {
                assert_eq!(fake.methods()[0], "server/discover");
                assert_eq!(
                    call.body["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"],
                    "2026-07-28"
                );
                assert!(!fake.methods().contains(&"initialize".to_string()));
            }
            Era::Legacy => {
                assert_eq!(
                    fake.methods()[..3],
                    ["server/discover", "initialize", "notifications/initialized"]
                );
                assert!(call.body["params"].get("_meta").is_none());
            }
        }
    }
}

#[tokio::test]
async fn a_slow_modern_stdio_server_is_still_modern() {
    let mut fake = Fake::new(FakeEra::Modern);
    fake.discover_delay = Duration::from_millis(300);
    let fake = Arc::new(fake);
    let t = duplex(&fake);
    let a = connect(&t).await.unwrap();
    assert_eq!(a.era, Era::Modern);
    assert!(
        !fake
            .methods()
            .contains(&"notifications/initialized".to_string())
    );
}

#[tokio::test]
async fn the_oldest_legacy_version_is_taken_over_stdio_only() {
    let mut fake = Fake::new(FakeEra::Legacy);
    fake.legacy_version = "2024-11-05".into();
    let fake = Arc::new(fake);
    let a = connect(&duplex(&fake)).await.unwrap();
    assert_eq!((a.era, a.version.as_str()), (Era::Legacy, "2024-11-05"));
}

#[tokio::test]
async fn tools_list_follows_its_pages() {
    let mut fake = Fake::new(FakeEra::Modern);
    fake.page = 2;
    *fake.tools.lock().unwrap() = (0..5)
        .map(|i| json!({"name": format!("t{i}"), "inputSchema": {"type":"object"}}))
        .collect();
    let fake = Arc::new(fake);
    let t = duplex(&fake);
    let s = Session {
        agreed: connect(&t).await.unwrap(),
    };
    let (tools, ttl) = list::fetch(
        t.as_ref(),
        &s,
        Duration::from_secs(5),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["t0", "t1", "t2", "t3", "t4"]);
    assert_eq!(ttl, Some(300_000));
    let cursors: Vec<Value> = fake
        .seen()
        .iter()
        .filter(|s| s.method() == "tools/list")
        .map(|s| s.body["params"]["cursor"].clone())
        .collect();
    assert_eq!(cursors, [Value::Null, json!("2"), json!("4")]);
}

// --- Through the manager, over HTTP ---

struct Rig {
    root: PathBuf,
    paths: Paths,
    store: Arc<MemoryKeyStore>,
    manager: Arc<Manager>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn rig(tag: &str) -> Rig {
    let root = std::env::temp_dir().join(format!(
        "low-mcp-{tag}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    let r = root.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| r.join("home")), None);
    let store = Arc::new(MemoryKeyStore::new());
    let keys = Keys::with_store(&paths, Some(store.clone()));
    let manager = Manager::new(paths.clone(), keys);
    Rig {
        root,
        paths,
        store,
        manager,
    }
}

fn http_cfg(name: &str, url: &str, f: impl FnOnce(&mut McpServer)) -> Config {
    let mut cfg = Config::default();
    let mut s = McpServer {
        url: Some(format!("{url}/mcp")),
        ..Default::default()
    };
    f(&mut s);
    cfg.mcp.servers.insert(name.into(), s);
    cfg
}

#[tokio::test]
async fn http_modern_sends_the_mirrored_headers() {
    let fake = Fake::new(FakeEra::Modern);
    *fake.tools.lock().unwrap() = vec![
        json!({"name":"execute_sql","description":"Run SQL. On a region.","inputSchema":{"type":"object",
            "properties":{"region":{"type":"string","x-mcp-header":"Region"},"query":{"type":"string"}}}}),
        json!({"name":"bad","inputSchema":{"type":"object",
            "properties":{"n":{"type":"number","x-mcp-header":"N"}}}}),
        json!({"name":"créer","inputSchema":{"type":"object"}}),
    ];
    let fake = Arc::new(fake);
    let url = fake.clone().serve_http().await;
    let r = rig("http-modern");
    let cfg = http_cfg("db", &url, |_| {});
    let info = r.manager.refresh(&cfg, None, "db").await.unwrap();
    assert_eq!(info.protocol.as_deref(), Some("2026-07-28"));
    assert_eq!(info.server.as_ref().unwrap().name, "fake-mcp");
    assert_eq!(info.tools_total, 3);
    assert!(
        info.tools[1]
            .rejected
            .as_deref()
            .unwrap()
            .contains("not a string")
    );
    assert_eq!(info.offered.full, 2);
    let discover = &fake.seen()[0];
    assert_eq!(discover.method(), "server/discover");
    assert_eq!(discover.header("mcp-protocol-version"), Some("2026-07-28"));
    assert_eq!(discover.header("mcp-method"), Some("server/discover"));
    assert_eq!(
        discover.header("accept"),
        Some("application/json, text/event-stream")
    );

    let src = r.manager.source(&cfg, &r.root, true).unwrap();
    let tools = src.tools(Profile::Full).tools;
    let names: Vec<&str> = tools.iter().map(|t| t.name()).collect();
    assert_eq!(names, ["mcp__db__execute_sql", "mcp__db__cr_er"]);
    let dir = r.root.join("work");
    std::fs::create_dir_all(&dir).unwrap();
    let cx = crate::tools::testutil::cx(&dir);
    let out = tools[0]
        .run(json!({"region":"Hello, 世界","query":"SELECT 1"}), &cx)
        .await
        .unwrap_or_else(|e| panic!("{e}: {:#?}", fake.seen().last()));
    assert_eq!(out.text, "execute_sql: ");
    let call = fake
        .seen()
        .into_iter()
        .find(|s| s.method() == "tools/call")
        .unwrap();
    assert_eq!(call.header("mcp-name"), Some("execute_sql"));
    assert_eq!(
        call.header("mcp-param-region"),
        Some("=?base64?SGVsbG8sIOS4lueVjA==?=")
    );
    // A name that is not plain ASCII goes encoded.
    tools[1].run(json!({}), &cx).await.unwrap();
    let call = fake
        .seen()
        .into_iter()
        .rfind(|s| s.method() == "tools/call")
        .unwrap();
    assert_eq!(
        call.header("mcp-name"),
        Some(super::headers::encode("créer").as_str())
    );
    r.manager.shutdown().await;
}

#[tokio::test]
async fn http_legacy_keeps_its_session_and_ends_it() {
    let fake = Arc::new(Fake::new(FakeEra::Legacy));
    let url = fake.clone().serve_http().await;
    let r = rig("http-legacy");
    let cfg = http_cfg("old", &url, |_| {});
    let info = r.manager.refresh(&cfg, None, "old").await.unwrap();
    assert_eq!(info.protocol.as_deref(), Some("2025-11-25"));
    assert_eq!(info.state, McpState::Running);
    let seen = fake.seen();
    assert_eq!(
        fake.methods(),
        [
            "server/discover",
            "initialize",
            "notifications/initialized",
            "tools/list"
        ]
    );
    let session = seen[2].header("mcp-session-id").unwrap().to_string();
    assert!(seen[1].header("mcp-session-id").is_none());
    assert_eq!(seen[3].header("mcp-session-id"), Some(session.as_str()));
    assert_eq!(seen[3].header("mcp-protocol-version"), Some("2025-11-25"));
    assert!(seen[3].header("mcp-method").is_none());
    r.manager.shutdown().await;
    let last = fake.seen().pop().unwrap();
    assert_eq!(last.http_method, "DELETE");
    assert_eq!(last.header("mcp-session-id"), Some(session.as_str()));
}

#[tokio::test]
async fn an_ended_legacy_session_is_started_again_for_a_listing_but_never_for_a_call() {
    let fake = Arc::new(Fake::new(FakeEra::Legacy));
    let url = fake.clone().serve_http().await;
    let r = rig("http-session");
    let cfg = http_cfg("old", &url, |_| {});
    r.manager.refresh(&cfg, None, "old").await.unwrap();
    fake.end_session();
    r.manager.refresh(&cfg, None, "old").await.unwrap();
    let inits = fake.methods().iter().filter(|m| *m == "initialize").count();
    assert_eq!(inits, 2, "{:?}", fake.methods());
    fake.end_session();
    let src = r.manager.source(&cfg, &r.root, true).unwrap();
    let tools = src.tools(Profile::Full).tools;
    let cx = crate::tools::testutil::cx(&r.root);
    match tools[0].run(json!({"text": "x"}), &cx).await {
        Err(ToolError::Failed(m)) => assert!(m.contains("not repeated"), "{m}"),
        other => panic!("{:?}", other.map(|o| o.text)),
    }
    let calls = fake.methods().iter().filter(|m| *m == "tools/call").count();
    assert_eq!(calls, 1, "a call is never sent twice");
    // The next call starts a new session.
    assert_eq!(
        tools[0].run(json!({"text": "x"}), &cx).await.unwrap().text,
        "echo: x"
    );
    r.manager.shutdown().await;
}

#[tokio::test]
async fn http_dual_era_and_sse_answers_are_modern() {
    let mut fake = Fake::new(FakeEra::Dual);
    fake.sse = true;
    let fake = Arc::new(fake);
    let url = fake.clone().serve_http().await;
    let r = rig("http-dual");
    let cfg = http_cfg("both", &url, |_| {});
    let info = r.manager.refresh(&cfg, None, "both").await.unwrap();
    assert_eq!(info.protocol.as_deref(), Some("2026-07-28"));
    assert_eq!(info.tools_total, 1);
    assert!(!fake.methods().contains(&"initialize".to_string()));
    r.manager.shutdown().await;
}

#[tokio::test]
async fn http_unsupported_version_retries_with_a_listed_one() {
    let mut fake = Fake::new(FakeEra::Dual);
    fake.refuse_modern = Some(vec!["2027-01-01".into(), "2025-06-18".into()]);
    fake.legacy_version = "2025-06-18".into();
    let fake = Arc::new(fake);
    let url = fake.clone().serve_http().await;
    let r = rig("http-32022");
    let cfg = http_cfg("x", &url, |_| {});
    let info = r.manager.refresh(&cfg, None, "x").await.unwrap();
    assert_eq!(info.protocol.as_deref(), Some("2025-06-18"));
    assert_eq!(fake.methods()[..2], ["server/discover", "initialize"]);
}

#[tokio::test]
async fn an_old_http_sse_server_is_named_as_such() {
    let mut fake = Fake::new(FakeEra::Legacy);
    fake.bare = Some(405);
    let fake = Arc::new(fake);
    let url = fake.clone().serve_http().await;
    let r = rig("http-old-sse");
    let cfg = http_cfg("old", &url, |_| {});
    let e = r.manager.refresh(&cfg, None, "old").await.unwrap_err();
    assert_eq!(e, era::OLD_SSE);
    let info = &r.manager.servers(&cfg, None)[0];
    assert_eq!(info.state, McpState::Failed);
    assert_eq!(info.error.as_deref(), Some(era::OLD_SSE));
}

#[tokio::test]
async fn a_401_with_resource_metadata_needs_oauth() {
    let mut fake = Fake::new(FakeEra::Modern);
    fake.key = Some(("authorization".into(), "Bearer right".into()));
    fake.oauth = true;
    let fake = Arc::new(fake);
    let url = fake.clone().serve_http().await;
    let r = rig("http-oauth");
    let cfg = http_cfg("gh", &url, |_| {});
    assert!(r.manager.refresh(&cfg, None, "gh").await.is_err());
    let info = &r.manager.servers(&cfg, None)[0];
    assert_eq!(info.state, McpState::NeedsOauth);
}

#[tokio::test]
async fn a_key_goes_only_to_the_origin_it_was_saved_for_and_never_into_a_log() {
    use std::io::Write;
    #[derive(Clone, Default)]
    struct Buf(Arc<std::sync::Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let logs = Buf::default();
    let w = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || w.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    const KEY: &str = "tk-secret-4242";
    let mut fake = Fake::new(FakeEra::Modern);
    fake.key = Some(("x-api-key".into(), KEY.into()));
    let fake = Arc::new(fake);
    let url = fake.clone().serve_http().await;
    let r = rig("http-key");
    let cfg = http_cfg("tracker", &url, |s| s.key_header = Some("X-API-Key".into()));
    let info = &r.manager.servers(&cfg, None)[0];
    assert_eq!(
        (info.state, info.key),
        (McpState::NeedsKey, McpKeySource::Missing)
    );
    r.manager.set_key(&cfg, None, "tracker", Some(KEY)).unwrap();
    let info = r.manager.refresh(&cfg, None, "tracker").await.unwrap();
    assert_eq!(info.key, McpKeySource::Keychain);
    assert!(
        fake.seen()
            .iter()
            .all(|s| s.header("x-api-key") == Some(KEY))
    );
    let saved = r.store.saved("mcp.tracker").unwrap();
    let origin = super::config::origin(&format!("{url}/mcp")).unwrap();
    assert!(saved.contains(&origin), "{saved}");

    // The same name at another address: the key stays behind.
    let other = Arc::new(Fake::new(FakeEra::Modern));
    let other_url = other.clone().serve_http().await;
    let moved = http_cfg("tracker", &other_url, |s| {
        s.key_header = Some("X-API-Key".into())
    });
    let info = &r.manager.servers(&moved, None)[0];
    assert_eq!(info.state, McpState::NeedsKey);
    assert_eq!(
        info.error.as_deref(),
        Some(format!("the saved key was for {origin}").as_str())
    );
    assert!(r.manager.refresh(&moved, None, "tracker").await.is_err());
    assert!(other.seen().iter().all(|s| s.header("x-api-key").is_none()));

    // The key never shows: not in a log, a server's info, or its cache.
    let listed = serde_json::to_string(&r.manager.servers(&cfg, None)).unwrap();
    assert!(!listed.contains(KEY));
    for entry in std::fs::read_dir(r.paths.cache.join("mcp")).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!text.contains(KEY));
    }
    r.manager.set_key(&cfg, None, "tracker", None).unwrap();
    assert!(r.store.saved("mcp.tracker").is_none());
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(!text.contains(KEY), "{text}");
    r.manager.shutdown().await;
}

#[tokio::test]
async fn results_errors_and_input_required_reach_the_model_as_text() {
    let mut fake = Fake::new(FakeEra::Modern);
    *fake.tools.lock().unwrap() = ["ok", "fails", "asks", "rpc"]
        .iter()
        .map(|n| json!({"name": n, "inputSchema": {"type":"object"}}))
        .collect();
    fake.call = Box::new(|name, _| match name {
        "ok" => {
            Reply::Result(json!({"resultType":"complete","content":[],"structuredContent":{"n":1}}))
        }
        "fails" => {
            Reply::Result(json!({"content":[{"type":"text","text":"no such repo"}],"isError":true}))
        }
        "asks" => Reply::Result(json!({"resultType":"input_required","inputRequests":{}})),
        _ => Reply::Error(-32602, "bad arguments".into()),
    });
    let fake = Arc::new(fake);
    let url = fake.clone().serve_http().await;
    let r = rig("http-results");
    let cfg = http_cfg("s", &url, |_| {});
    r.manager.refresh(&cfg, None, "s").await.unwrap();
    let src = r.manager.source(&cfg, &r.root, true).unwrap();
    let tools = src.tools(Profile::Full).tools;
    let cx = crate::tools::testutil::cx(&r.root);
    let out = tools[0].run(json!({}), &cx).await.unwrap();
    assert_eq!(out.text, r#"{"n":1}"#);
    let out = tools[1].run(json!({}), &cx).await.unwrap();
    assert!(out.is_error && out.text == "no such repo");
    let out = tools[2].run(json!({}), &cx).await.unwrap();
    assert!(out.is_error && out.text == super::result::INPUT_REQUIRED);
    match tools[3].run(json!({}), &cx).await {
        Err(ToolError::Failed(m)) => assert_eq!(m, "MCP error -32602: bad arguments"),
        other => panic!("{:?}", other.map(|o| o.text)),
    }
    r.manager.shutdown().await;
}

#[tokio::test]
async fn caps_apply_per_profile_and_specs_are_the_same_every_open() {
    let fake = Fake::new(FakeEra::Modern);
    *fake.tools.lock().unwrap() = (0..12)
        .map(|i| json!({"name": format!("tool{i}"), "description": "A tool. Long words.",
            "inputSchema": {"type":"object","properties":{"a":{"type":"string","description":"the a"}}}}))
        .collect();
    let fake = Arc::new(fake);
    let url = fake.clone().serve_http().await;
    let r = rig("caps");
    let mut cfg = http_cfg("s", &url, |s| s.exclude = vec!["tool1".into()]);
    cfg.mcp.max_tools_full = 10;
    cfg.mcp.max_tools_lean = 3;
    let info = r.manager.refresh(&cfg, None, "s").await.unwrap();
    assert_eq!((info.offered.full, info.offered.lean), (10, 3));
    assert!(info.spec_tokens.full > info.spec_tokens.lean);
    assert!(info.tools[1].rejected.is_some());
    assert_eq!(info.tools[2].offered.len(), 2);
    assert!(info.tools[11].offered.is_empty() && info.tools[11].rejected.is_none());
    let spec_json = |p: Profile| {
        let src = r.manager.source(&cfg, &r.root, true).unwrap();
        let specs: Vec<_> = src.tools(p).tools.iter().map(|t| t.spec(p)).collect();
        serde_json::to_string(&specs).unwrap()
    };
    assert_eq!(spec_json(Profile::Full), spec_json(Profile::Full));
    let lean: Vec<Value> = serde_json::from_str(&spec_json(Profile::Lean)).unwrap();
    assert_eq!(lean.len(), 3);
    // A second manager (another host start) reads the same cache: the same bytes.
    let keys = Keys::with_store(&r.paths, Some(Arc::new(MemoryKeyStore::new())));
    let again = Manager::new(r.paths.clone(), keys);
    let src = again.source(&cfg, &r.root, true).unwrap();
    assert!(!src.wants_listing());
    let specs: Vec<_> = src
        .tools(Profile::Full)
        .tools
        .iter()
        .map(|t| t.spec(Profile::Full))
        .collect();
    assert_eq!(
        serde_json::to_string(&specs).unwrap(),
        spec_json(Profile::Full)
    );
    cfg.mcp.max_tools_lean = 0;
    let src = r.manager.source(&cfg, &r.root, true).unwrap();
    assert!(src.tools(Profile::Lean).tools.is_empty());
    r.manager.shutdown().await;
}

#[tokio::test]
async fn opening_reads_caches_only_and_the_first_turn_lists() {
    let fake = Arc::new(Fake::new(FakeEra::Modern));
    let url = fake.clone().serve_http().await;
    let r = rig("lazy");
    let cfg = http_cfg("s", &url, |_| {});
    let src = r.manager.source(&cfg, &r.root, true).unwrap();
    assert!(src.tools(Profile::Full).tools.is_empty());
    assert!(fake.seen().is_empty(), "nothing is asked at open");
    assert!(src.wants_listing());
    let stamp = src.stamp();
    let notices = src.list(&CancellationToken::new()).await;
    assert!(notices.is_empty(), "{notices:?}");
    assert!(src.stamp() > stamp);
    assert_eq!(src.tools(Profile::Full).tools.len(), 1);
    assert!(!src.wants_listing());
    // A server that cannot start is named in a notice, and not tried again at once.
    let broken = http_cfg("gone", &crate::testserver::closed_url(), |s| {
        s.start_timeout_secs = 2
    });
    let src = r.manager.source(&broken, &r.root, true).unwrap();
    let notices = src.list(&CancellationToken::new()).await;
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].1.starts_with("MCP server `gone` did not start"),
        "{notices:?}"
    );
    assert!(!src.wants_listing());
    r.manager.shutdown().await;
}

#[test]
fn listen_is_not_supported_yet() {
    assert!(listen().is_err());
}
