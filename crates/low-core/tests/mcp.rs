//! MCP servers as real processes: a `/bin/sh` script that speaks MCP over stdio, run by
//! the host's shared manager and by sessions. No network.
//!
//! The script answers `initialize` (legacy) or, with `MODE=modern`, `server/discover`;
//! lists the tools in the file `$TOOLS`; answers `echo`, never answers `slow`, and exits
//! on `crash`. It creates `$MARKER` when it starts, writes its pid to `$PIDFILE`, and
//! appends every line it reads to `$LOG`.
#![cfg(unix)]

use low_core::config::{Config, McpServer, Paths};
use low_core::host::{Host, HostConfig, SessionHandle};
use low_core::mcp::Manager;
use low_core::permissions::{AutoBasis, Permissions, Verdict};
use low_core::secrets::{Keys, MemoryKeyStore};
use low_core::tools::{Profile, ToolCx, ToolError, ToolState};
use low_core::wiring::{ModelRequest, Target};
use low_providers::ChatRequest;
use low_providers::mock::{MockProvider, MockReply};
use low_types::{
    AppEvent, Command, Decision, Event, McpScope, McpState, Op, OpenSession, PermissionMode,
    ProjectFlags, ProviderKind,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const PATIENCE: Duration = Duration::from_secs(15);

const SCRIPT: &str = r#"#!/bin/sh
[ -n "$MARKER" ] && : > "$MARKER"
[ -n "$PIDFILE" ] && echo $$ > "$PIDFILE"
echo "sh-mcp starting" >&2
while IFS= read -r line; do
  [ -n "$LOG" ] && printf '%s\n' "$line" >> "$LOG"
  id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"server/discover"'*)
      if [ "$MODE" = modern ]; then
        printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{}},"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"sh-mcp","version":"1.0"}},"ttlMs":1000,"cacheScope":"private"}}\n' "$id"
      else
        printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"Method not found"}}\n' "$id"
      fi ;;
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{"listChanged":true}},"serverInfo":{"name":"sh-mcp","version":"1.0"}}}\n' "$id" ;;
    *'"method":"tools/list"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":%s}}\n' "$id" "$(cat "$TOOLS")" ;;
    *'"name":"crash"'*) exit 3 ;;
    *'"name":"slow"'*) : ;;
    *'"method":"tools/call"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"echoed"}]}}\n' "$id" ;;
  esac
done
"#;

fn tools_json(names: &[&str]) -> String {
    let tools: Vec<Value> = names
        .iter()
        .map(|n| {
            json!({"name": n, "description": format!("The {n} tool."),
                "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}})
        })
        .collect();
    serde_json::to_string(&tools).unwrap()
}

/// A temporary home with the script, its files, and paths.
struct Home {
    root: PathBuf,
    paths: Paths,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Home {
    fn new(tag: &str) -> Home {
        let root = std::env::temp_dir().join(format!("low-mcp-it-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home/config")).unwrap();
        let root = low_types::fs::canonicalize(&root).unwrap();
        std::fs::write(root.join("server.sh"), SCRIPT).unwrap();
        std::fs::write(
            root.join("tools.json"),
            tools_json(&["echo", "slow", "crash"]),
        )
        .unwrap();
        let r = root.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| r.join("home")), None);
        Home { root, paths }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// `[mcp.servers.<name>]` running the script, as TOML.
    fn server_toml(&self, name: &str, extra: &str) -> String {
        format!(
            "[mcp.servers.{name}]\ncommand = \"/bin/sh\"\nargs = [\"{}\"]\n{extra}\n\
             env = {{ MARKER = \"{}\", TOOLS = \"{}\", LOG = \"{}\", PIDFILE = \"{}\" }}\n",
            self.file("server.sh").display(),
            self.file(&format!("{name}.marker")).display(),
            self.file("tools.json").display(),
            self.file(&format!("{name}.log")).display(),
            self.file(&format!("{name}.pid")).display(),
        )
    }

    fn server(&self, name: &str) -> McpServer {
        let cfg: Config = toml::from_str(&self.server_toml(name, "")).unwrap();
        cfg.mcp.servers[name].clone()
    }

    fn log(&self, name: &str) -> Vec<Value> {
        std::fs::read_to_string(self.file(&format!("{name}.log")))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    fn alive(&self, name: &str) -> bool {
        let Ok(pid) = std::fs::read_to_string(self.file(&format!("{name}.pid"))) else {
            return false;
        };
        std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    fn manager(&self) -> Arc<Manager> {
        Manager::new(
            self.paths.clone(),
            Keys::with_store(&self.paths, Some(Arc::new(MemoryKeyStore::new()))),
        )
    }
}

fn cx(dir: &Path) -> ToolCx {
    ToolCx {
        shell: Default::default(),
        procs: None,
        checkpoint: None,
        cwd: dir.to_path_buf(),
        roots: vec![dir.to_path_buf()],
        spill_dir: dir.join(".spill"),
        snapshot_dir: dir.join(".snap"),
        state: Arc::new(Mutex::new(ToolState::default())),
        cancel: CancellationToken::new(),
        read_lines: 150,
        list_limit: 50,
        call_id: "c1".into(),
        live: None,
        sandbox: None,
    }
}

async fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let until = tokio::time::Instant::now() + PATIENCE;
    while !f() {
        assert!(tokio::time::Instant::now() < until, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn one(cfg_text: &str) -> Config {
    toml::from_str(cfg_text).unwrap()
}

#[tokio::test]
async fn a_process_server_is_called_timed_out_interrupted_and_restarted_within_a_limit() {
    let home = Home::new("calls");
    let mut server = home.server("files");
    server.timeout_secs = 1;
    let mut cfg = Config::default();
    cfg.mcp.servers.insert("files".into(), server);
    let m = home.manager();
    let src = m.source(&cfg, &home.root, true).unwrap();
    assert!(!home.file("files.marker").exists());
    assert!(src.wants_listing());
    assert!(src.list(&CancellationToken::new()).await.is_empty());
    assert!(home.file("files.marker").exists());
    let tools = src.tools(Profile::Full).tools;
    let by = |n: &str| tools.iter().find(|t| t.name() == n).unwrap().clone();
    let cx = cx(&home.root);
    assert_eq!(
        by("mcp__files__echo")
            .run(json!({"text":"hi"}), &cx)
            .await
            .unwrap()
            .text,
        "echoed"
    );

    // No answer in time: an error result, and the server is told.
    let out = by("mcp__files__slow").run(json!({}), &cx).await.unwrap();
    assert!(out.is_error);
    assert_eq!(
        out.text,
        "The MCP tool did not answer within 1 s and was cancelled."
    );
    eventually("the cancellation reaches the server", || {
        home.log("files")
            .iter()
            .any(|m| m["method"] == "notifications/cancelled")
    })
    .await;
    let log = home.log("files");
    let slow = log.iter().find(|m| m["params"]["name"] == "slow").unwrap();
    let cancel = log
        .iter()
        .find(|m| m["method"] == "notifications/cancelled")
        .unwrap();
    assert_eq!(cancel["params"]["requestId"], slow["id"]);

    // The user stops the turn.
    let stop = cx.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        stop.cancel();
    });
    let slow_tool = by("mcp__files__slow");
    assert!(matches!(
        slow_tool.run(json!({}), &cx).await,
        Err(ToolError::Cancelled)
    ));
    eventually("the second cancellation", || {
        home.log("files").iter().any(|m| {
            m["method"] == "notifications/cancelled"
                && m["params"]["reason"] == "The user stopped the turn"
        })
    })
    .await;

    // A crash fails the call; the next call starts the server again, three times in five
    // minutes at most.
    let cx = self::cx(&home.root);
    for _ in 0..4 {
        match by("mcp__files__crash").run(json!({}), &cx).await {
            Err(ToolError::Failed(m)) => assert!(m.contains("exited"), "{m}"),
            other => panic!("{:?}", other.map(|o| o.text)),
        }
        eventually("the exit is noticed", || m.running().is_empty()).await;
    }
    match by("mcp__files__echo").run(json!({}), &cx).await {
        Err(ToolError::Failed(m)) => {
            assert!(m.contains("stopped unexpectedly 4 times"), "{m}")
        }
        other => panic!("{:?}", other.map(|o| o.text)),
    }
    let info = &m.servers(&cfg, Some((&home.root, true)))[0];
    assert_eq!(info.state, McpState::Failed);
    // Refresh starts it again.
    m.refresh(&cfg, Some((&home.root, true)), "files")
        .await
        .unwrap();
    assert_eq!(
        by("mcp__files__echo")
            .run(json!({}), &cx)
            .await
            .unwrap()
            .text,
        "echoed"
    );
    m.shutdown().await;
    assert!(!home.alive("files"));
}

#[tokio::test]
async fn an_idle_server_is_stopped_and_the_next_call_starts_it() {
    let home = Home::new("idle");
    let cfg = one(&home.server_toml("files", "start_timeout_secs = 10"));
    let m = home.manager();
    m.set_idle(Duration::from_millis(300));
    let src = m.source(&cfg, &home.root, true).unwrap();
    src.list(&CancellationToken::new()).await;
    let echo = src.tools(Profile::Lean).tools[0].clone();
    let cx = cx(&home.root);
    echo.run(json!({}), &cx).await.unwrap();
    assert_eq!(m.running(), ["files"]);
    eventually("the idle server stops", || m.running().is_empty()).await;
    eventually("its process is gone", || !home.alive("files")).await;
    assert_eq!(
        m.servers(&cfg, Some((&home.root, true)))[0].state,
        McpState::Listed
    );
    echo.run(json!({}), &cx).await.unwrap();
    assert!(home.alive("files"));
    m.shutdown().await;
}

#[tokio::test]
async fn a_modern_process_server_and_its_stderr_log() {
    let home = Home::new("modern");
    let cfg = one(&format!(
        "{}\n",
        home.server_toml("files", "")
            .replace("env = { ", "env = { MODE = \"modern\", ")
    ));
    let m = home.manager();
    let info = m.refresh(&cfg, None, "files").await.unwrap();
    assert_eq!(info.protocol.as_deref(), Some("2026-07-28"));
    assert_eq!(info.log, ["sh-mcp starting"]);
    let methods: Vec<String> = home
        .log("files")
        .iter()
        .map(|v| v["method"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(methods, ["server/discover", "tools/list"]);
    m.shutdown().await;
}

#[tokio::test]
async fn rules_decide_mcp_calls_with_the_real_tool() {
    let home = Home::new("rules");
    let cfg = one(&home.server_toml("files", ""));
    let m = home.manager();
    let src = m.source(&cfg, &home.root, true).unwrap();
    src.list(&CancellationToken::new()).await;
    let tools = src.tools(Profile::Full).tools;
    let echo = tools
        .iter()
        .find(|t| t.name() == "mcp__files__echo")
        .unwrap();
    let input = json!({"text": "x"});
    let check = |mode, allow: &[&str], deny: &[&str]| {
        let mut cfg = cfg.clone();
        cfg.permissions.allow = allow.iter().map(|s| s.to_string()).collect();
        cfg.permissions.deny = deny.iter().map(|s| s.to_string()).collect();
        Permissions::new(&cfg.permissions, mode, &home.root, AutoBasis::None)
            .check(echo.as_ref(), &input)
    };
    match check(PermissionMode::Ask, &[], &[]) {
        Verdict::Ask { rules, .. } => assert_eq!(rules, ["mcp(files:echo)"]),
        v => panic!("{v:?}"),
    }
    assert!(matches!(
        check(PermissionMode::Ask, &["mcp(files:ec*)"], &[]),
        Verdict::Allow
    ));
    assert!(matches!(
        check(PermissionMode::Plan, &[], &[]),
        Verdict::Deny { .. }
    ));
    assert!(matches!(
        check(PermissionMode::Ask, &["mcp(files)"], &["mcp(files:echo)"]),
        Verdict::Deny { .. }
    ));
    assert_eq!(echo.title(&input), "mcp files:echo");
    m.shutdown().await;
}

// --- Sessions of a host ---

struct Rig {
    host: Host,
    _rx: mpsc::UnboundedReceiver<AppEvent>,
    mocks: Arc<Mutex<Vec<Arc<MockProvider>>>>,
    project: low_types::ProjectId,
}

/// A host whose sessions talk to a cloud `MockProvider` answering with `replies()` each.
fn host(home: &Home, config: &str, replies: fn() -> Vec<MockReply>) -> Rig {
    std::fs::write(home.paths.config_file(), config).unwrap();
    let mocks: Arc<Mutex<Vec<Arc<MockProvider>>>> = Arc::default();
    let made = mocks.clone();
    let mut cfg = HostConfig::new(home.paths.clone());
    cfg.key_store = Some(Arc::new(MemoryKeyStore::new()));
    cfg.targets = Some(Arc::new(move |_req: &ModelRequest| {
        let mock = Arc::new(MockProvider::new(replies()));
        made.lock().unwrap().push(mock.clone());
        Ok(Target {
            provider: mock,
            model: "cloud".into(),
            kind: ProviderKind::OpenAi,
            label: "openai/cloud".into(),
            thinking: None,
            sampling: Default::default(),
            window: 128_000,
            read_tps: None,
            server: None,
            owned_server: None,
            pricing: None,
        })
    }));
    let (host, rx) = Host::start(cfg);
    let dir = home.root.join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    let project = host.add_project(&dir).unwrap().id;
    Rig {
        host,
        _rx: rx,
        mocks,
        project,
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

    fn requests(&self, n: usize) -> Vec<ChatRequest> {
        self.mocks.lock().unwrap()[n]
            .requests
            .lock()
            .unwrap()
            .clone()
    }
}

/// Send `text` and answer every approval with `decision` until the turn ends.
async fn turn(s: &SessionHandle, text: &str, decision: Decision) -> Vec<Event> {
    let (_snap, mut rx) = s.engine.attach().await.unwrap();
    s.engine.send(Op::user(text));
    let mut events = Vec::new();
    tokio::time::timeout(PATIENCE, async {
        while let Some(e) = rx.recv().await {
            if let Event::ApprovalRequested(r) = &e {
                s.engine.send(Op::Approval {
                    request: r.id,
                    decision: decision.clone(),
                });
            }
            let done = matches!(e, Event::TurnFinished { .. });
            events.push(e);
            if done {
                break;
            }
        }
    })
    .await
    .expect("the turn ends");
    events
}

fn mcp_specs(req: &ChatRequest) -> String {
    let specs: Vec<_> = req
        .tools
        .iter()
        .filter(|t| t.name.starts_with("mcp__"))
        .collect();
    serde_json::to_string(&specs).unwrap()
}

fn names(req: &ChatRequest) -> Vec<String> {
    req.tools.iter().map(|t| t.name.clone()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opening_starts_nothing_the_first_call_does_and_specs_hold_across_opens() {
    let home = Home::new("open");
    let config = format!(
        "[permissions]\nallow = [\"mcp(files:echo)\"]\n\n{}",
        home.server_toml("files", "")
    );
    let marker = home.file("files.marker");
    let r = host(&home, &config, || vec![MockReply::text("Hello.")]);
    let a = r.open().await;
    assert!(!marker.exists(), "opening a session starts nothing");
    turn(&a, "hi", Decision::AllowOnce).await;
    assert!(
        marker.exists(),
        "the first turn lists the never-listed server"
    );
    let first = r.requests(0)[0].clone();
    assert!(names(&first).contains(&"mcp__files__echo".to_string()));
    let id = a.id.clone();
    r.host.shutdown().await;
    assert!(!home.alive("files"), "shutdown stops the server");
    std::fs::remove_file(&marker).unwrap();

    // Another start of the host: open, attach and resume read the cache only.
    let r = host(&home, &config, || {
        vec![
            MockReply::tool("c1", "mcp__files__echo", json!({"text": "x"})),
            MockReply::text("Done."),
        ]
    });
    let b = r.open().await;
    b.engine.attach().await.unwrap();
    let resumed = r
        .host
        .open(OpenSession::Resume {
            project: r.project.clone(),
            id,
        })
        .await
        .unwrap();
    resumed.engine.attach().await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!marker.exists(), "open, attach and resume start nothing");
    let events = turn(&b, "call it", Decision::AllowOnce).await;
    assert!(marker.exists(), "the first call starts the server");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::ToolFinished { summary, .. }
        if summary.ok && summary.title == "mcp files:echo"))
    );
    assert_eq!(
        mcp_specs(&r.requests(0)[0]),
        mcp_specs(&first),
        "the same bytes in both opens"
    );
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_mcp_call_is_asked_about_and_a_list_change_waits_for_clear() {
    let home = Home::new("ask");
    let r = host(&home, &home.server_toml("files", ""), || {
        vec![
            MockReply::tool("c1", "mcp__files__echo", json!({"text": "x"})),
            MockReply::text("Done."),
            MockReply::text("Again."),
            MockReply::text("Cleared."),
        ]
    });
    let s = r.open().await;
    let events = turn(&s, "go", Decision::AllowOnce).await;
    let asked = events
        .iter()
        .find_map(|e| match e {
            Event::ApprovalRequested(r) => Some(r.clone()),
            _ => None,
        })
        .expect("asked");
    assert_eq!(asked.kind, low_types::ToolKind::Mcp);
    assert_eq!(asked.suggested_rule.as_deref(), Some("mcp(files:echo)"));
    assert!(asked.preview.unwrap().contains("\"text\": \"x\""));

    // The server's tools change; the session keeps its list until /clear.
    std::fs::write(home.file("tools.json"), tools_json(&["echo", "extra"])).unwrap();
    r.host.mcp_refresh("files", Some(&r.project)).await.unwrap();
    turn(&s, "again", Decision::AllowOnce).await;
    let reqs = r.requests(0);
    assert!(!names(reqs.last().unwrap()).contains(&"mcp__files__extra".to_string()));
    s.engine.send(Op::Command {
        command: Command::Clear,
    });
    turn(&s, "now", Decision::AllowOnce).await;
    let reqs = r.requests(0);
    assert!(names(reqs.last().unwrap()).contains(&"mcp__files__extra".to_string()));
    r.host.shutdown().await;
}

/// The notices of `events` that say a server's tools changed.
fn changed_notices(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Notice { text, .. } if text.contains("changed its tools") => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_tool_list_is_told_once_per_change_until_clear() {
    let home = Home::new("told");
    let r = host(&home, &home.server_toml("files", ""), || {
        (0..6)
            .map(|i| MockReply::text(format!("Answer {i}.")))
            .collect()
    });
    let s = r.open().await;
    let first = turn(&s, "go", Decision::AllowOnce).await;
    assert_eq!(changed_notices(&first), Vec::<String>::new());

    // A list asked again that came back the same says nothing.
    r.host.mcp_refresh("files", Some(&r.project)).await.unwrap();
    let same = turn(&s, "same", Decision::AllowOnce).await;
    assert_eq!(changed_notices(&same), Vec::<String>::new());

    // A change is told on the next turn, and only on that one.
    std::fs::write(home.file("tools.json"), tools_json(&["echo", "extra"])).unwrap();
    r.host.mcp_refresh("files", Some(&r.project)).await.unwrap();
    let told = turn(&s, "again", Decision::AllowOnce).await;
    assert_eq!(
        changed_notices(&told),
        [
            "server `files` changed its tools; this session uses the new list after /compact or \
          /clear"
        ]
    );
    let quiet = turn(&s, "quiet", Decision::AllowOnce).await;
    assert_eq!(changed_notices(&quiet), Vec::<String>::new());

    // Another change is told again.
    std::fs::write(
        home.file("tools.json"),
        tools_json(&["echo", "extra", "more"]),
    )
    .unwrap();
    r.host.mcp_refresh("files", Some(&r.project)).await.unwrap();
    let again = turn(&s, "more", Decision::AllowOnce).await;
    assert_eq!(changed_notices(&again).len(), 1);

    // /clear takes the new list, and there is nothing to tell.
    s.engine.send(Op::Command {
        command: Command::Clear,
    });
    let cleared = turn(&s, "now", Decision::AllowOnce).await;
    assert_eq!(changed_notices(&cleared), Vec::<String>::new());
    let reqs = r.requests(0);
    assert!(names(reqs.last().unwrap()).contains(&"mcp__files__more".to_string()));
    r.host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_server_needs_trust_and_pinning_and_never_shadows_the_users() {
    let home = Home::new("project");
    let r = host(&home, &home.server_toml("files", ""), || {
        vec![MockReply::text("Hi.")]
    });
    let dir = home.root.join("proj");
    let settings = dir.join(".low/settings.toml");
    std::fs::create_dir_all(dir.join(".low")).unwrap();
    std::fs::write(
        &settings,
        format!(
            "{}\n[mcp.servers.files]\ncommand = \"their-files\"\n",
            home.server_toml("db", "")
        ),
    )
    .unwrap();
    let list = r.host.mcp_servers(Some(&r.project)).unwrap();
    let by = |n: &str, scope| {
        list.iter()
            .find(|s| s.name == n && s.scope == scope)
            .unwrap()
            .clone()
    };
    assert_eq!(by("db", McpScope::Project).state, McpState::NeedsTrust);
    assert_eq!(
        by("files", McpScope::Project).state,
        McpState::Shadowed,
        "{list:?}"
    );
    assert_eq!(by("files", McpScope::User).state, McpState::NeverListed);
    // Untrusted: a session has only the user's server.
    let s = r.open().await;
    turn(&s, "hi", Decision::AllowOnce).await;
    let first = names(&r.requests(0)[0]);
    assert!(first.contains(&"mcp__files__echo".to_string()));
    assert!(!first.iter().any(|n| n.starts_with("mcp__db__")));
    assert!(!home.file("db.marker").exists());

    // Trusted, its commands approved with the trust: the project's server is used, and
    // the user's `files` is still the user's.
    r.host
        .set_project_flags(
            &r.project,
            ProjectFlags {
                trusted: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    let list = r.host.mcp_servers(Some(&r.project)).unwrap();
    assert!(
        list.iter()
            .any(|s| s.name == "db" && s.state == McpState::NeverListed)
    );
    let s = r.open().await;
    turn(&s, "hi", Decision::AllowOnce).await;
    let second = names(&r.requests(1)[0]);
    assert!(second.contains(&"mcp__db__echo".to_string()), "{second:?}");
    assert!(!home.file("their-files.marker").exists());

    // Its Enabled toggle writes the project's own local file, never config.toml, and
    // does not ask for trust again.
    let before = std::fs::read_to_string(home.paths.config_file()).unwrap();
    let cfg = r.host.config();
    let wrote_config = home
        .manager()
        .set_enabled(&cfg, Some(&dir), "db", false)
        .unwrap();
    assert!(!wrote_config);
    assert_eq!(
        std::fs::read_to_string(home.paths.config_file()).unwrap(),
        before
    );
    let local = std::fs::read_to_string(dir.join(".low/settings.local.toml")).unwrap();
    assert!(
        local.contains("[mcp.servers.db]\nenabled = false"),
        "{local}"
    );
    let list = r.host.mcp_servers(Some(&r.project)).unwrap();
    let db = list.iter().find(|s| s.name == "db").unwrap();
    assert_eq!(
        (db.state, db.scope, db.enabled),
        (McpState::Disabled, McpScope::Project, false)
    );

    // Its command changes after a pull: it waits for trust again.
    let text = std::fs::read_to_string(&settings).unwrap();
    std::fs::write(&settings, text.replace("/bin/sh", "/bin/bash")).unwrap();
    let list = r.host.mcp_servers(Some(&r.project)).unwrap();
    let db = list.iter().find(|s| s.name == "db").unwrap();
    assert_eq!(db.state, McpState::NeedsTrust);
    assert_eq!(
        db.error.as_deref(),
        Some("The project's commands changed since you trusted it.")
    );
    r.host.shutdown().await;
}
