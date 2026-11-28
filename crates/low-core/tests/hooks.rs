//! Hooks run as commands (`[hooks]`, docs/hooks.md): what they read on stdin and in their
//! environment, what each exit means, timeouts and interrupts, `match`, the order of the
//! layers, and command pinning for a project's hooks. The engine tests run a scripted
//! `MockProvider`; every hook is a `/bin/sh` line in a temporary folder. No network.

#![cfg(unix)]

use low_core::config::{Config, Hook, HooksConfig, Paths};
use low_core::engine::{self, EngineConfig, Extras};
use low_core::hooks::{self, CommandHooks, HookCall, Hooks, Post, Pre};
use low_core::tools::{Bash, Edit, Tool, ToolCx, ToolError, ToolOutput};
use low_core::wiring::{SessionOptions, Target};
use low_providers::mock::{MockProvider, MockReply};
use low_types::{
    ApprovalRequest, Decision, Event, Op, PermissionMode, ProviderKind, SessionId, StopReason,
    ToolKind, ToolSpec,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "low-hooks-{tag}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn hook(matcher: Option<&str>, command: &str) -> Hook {
    Hook {
        matcher: matcher.map(str::to_string),
        command: command.to_string(),
        timeout_secs: None,
    }
}

fn pre_hooks(dir: &Path, list: Vec<Hook>) -> CommandHooks {
    let cfg = HooksConfig {
        pre_tool_use: list,
        ..Default::default()
    };
    CommandHooks::new(&cfg, dir)
}

fn post_hooks(dir: &Path, list: Vec<Hook>) -> CommandHooks {
    let cfg = HooksConfig {
        post_tool_use: list,
        ..Default::default()
    };
    CommandHooks::new(&cfg, dir)
}

/// An MCP server's tool, as the MCP lane registers it.
struct McpTool;

#[async_trait::async_trait]
impl Tool for McpTool {
    fn name(&self) -> &str {
        "mcp__tracker__create_issue"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Mcp
    }
    fn spec(&self, _: low_core::tools::Profile) -> ToolSpec {
        ToolSpec {
            name: self.name().into(),
            description: "Create an issue".into(),
            input_schema: json!({"type": "object"}),
        }
    }
    fn rule_subject(&self, _: &Value) -> Option<(&'static str, String)> {
        Some(("mcp", "tracker:create_issue".into()))
    }
    async fn run(&self, _: Value, _: &ToolCx) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::ok("created"))
    }
}

fn session() -> SessionId {
    SessionId("20261128-2210-k3f9aq".into())
}

fn call<'a>(
    session: &'a SessionId,
    tool: &'a dyn Tool,
    input: &'a Value,
    title: &'a str,
) -> HookCall<'a> {
    HookCall {
        session,
        tool: tool.name(),
        call: "toolu_01",
        title,
        input,
        subject: tool,
        agent: None,
        mode: PermissionMode::Ask,
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

#[tokio::test]
async fn the_stdin_json_is_exactly_as_documented() {
    let dir = tmp("stdin");
    let cwd = dir.display().to_string();
    let cfg = HooksConfig {
        pre_tool_use: vec![hook(None, "cat > pre.json")],
        post_tool_use: vec![hook(None, "cat > post.json")],
        stop: vec![hook(None, "cat > stop.json")],
    };
    let h = CommandHooks::new(&cfg, &dir);
    let id = session();
    let cancel = CancellationToken::new();
    let input = json!({"command": "git push"});
    let c = call(&id, &Bash, &input, "bash git push");
    assert_eq!(
        h.pre_tool(&c, &cancel).await,
        Pre::Continue { warnings: vec![] }
    );
    assert_eq!(
        read(&dir.join("pre.json")),
        format!(
            "{{\"event\":\"pre_tool_use\",\"session\":\"20261128-2210-k3f9aq\",\"cwd\":{},\"mode\":\"ask\",\
             \"tool\":\"bash\",\"call\":\"toolu_01\",\"title\":\"bash git push\",\"input\":{{\"command\":\"git push\"}}}}\n",
            json!(cwd)
        )
    );

    let input = json!({"title": "Crash"});
    let mut c = call(&id, &McpTool, &input, "mcp tracker:create_issue");
    c.call = "toolu_02";
    let long = "x".repeat(20 * 1024);
    assert_eq!(
        h.post_tool(&c, true, &long, 812, &cancel).await,
        Post::default()
    );
    let post: Value = serde_json::from_str(&read(&dir.join("post.json"))).unwrap();
    let keys: Vec<&str> = post
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut want = vec![
        "event",
        "session",
        "cwd",
        "mode",
        "tool",
        "mcp",
        "call",
        "title",
        "input",
        "ok",
        "output",
        "output_truncated",
        "elapsed_ms",
    ];
    // serde_json's map sorts its keys: compare as sets, and the order on the raw line.
    want.sort();
    let mut got = keys.clone();
    got.sort();
    assert_eq!(got, want);
    let raw = read(&dir.join("post.json"));
    let order = [
        "\"event\"",
        "\"session\"",
        "\"cwd\"",
        "\"mode\"",
        "\"tool\"",
        "\"mcp\"",
        "\"call\"",
        "\"title\"",
        "\"input\"",
        "\"ok\"",
        "\"output\"",
        "\"output_truncated\"",
        "\"elapsed_ms\"",
    ];
    let at: Vec<usize> = order.iter().map(|k| raw.find(k).unwrap()).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{raw}");
    assert_eq!(post["event"], "post_tool_use");
    assert_eq!(post["tool"], "mcp__tracker__create_issue");
    assert_eq!(
        post["mcp"],
        json!({"server": "tracker", "tool": "create_issue"})
    );
    assert_eq!(post["title"], "mcp tracker:create_issue");
    assert_eq!(post["ok"], true);
    assert_eq!(post["output"].as_str().unwrap().len(), 16 * 1024);
    assert_eq!(post["output_truncated"], true);
    assert_eq!(post["elapsed_ms"], 812);
    assert!(raw.ends_with("}\n"));

    let last = "é".repeat(3000);
    let warnings = h
        .on_stop(&id, &StopReason::EndTurn, 7, &last, &cancel)
        .await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let stop = read(&dir.join("stop.json"));
    let head = &last[..4096];
    assert_eq!(
        stop,
        format!(
            "{{\"event\":\"stop\",\"session\":\"20261128-2210-k3f9aq\",\"cwd\":{},\"reason\":\"end_turn\",\
             \"turn\":7,\"last_message\":{}}}\n",
            json!(cwd),
            json!(head)
        )
    );
}

#[tokio::test]
async fn a_sub_agents_calls_carry_agent() {
    let dir = tmp("agent");
    let h = pre_hooks(&dir, vec![hook(None, "cat > pre.json")]);
    let id = session();
    let input = json!({"pattern": "fn main"});
    let mut c = call(&id, &Bash, &input, "grep fn main");
    c.agent = Some("find the tests");
    c.mode = PermissionMode::AcceptEdits;
    h.pre_tool(&c, &CancellationToken::new()).await;
    let raw = read(&dir.join("pre.json"));
    assert!(raw.ends_with(",\"agent\":\"find the tests\"}\n"), "{raw}");
    assert!(raw.contains("\"mode\":\"accept-edits\""), "{raw}");
}

#[tokio::test]
async fn exit_2_blocks_with_stderr_and_skips_the_later_hooks() {
    let dir = tmp("block");
    let h = pre_hooks(
        &dir,
        vec![
            hook(None, "echo first >> ran"),
            hook(None, "echo 'pushing to main is not allowed' >&2; exit 2"),
            hook(None, "echo third >> ran"),
        ],
    );
    let id = session();
    let input = json!({"command": "git push"});
    let got = h
        .pre_tool(
            &call(&id, &Bash, &input, "bash git push"),
            &CancellationToken::new(),
        )
        .await;
    assert_eq!(
        got,
        Pre::Block {
            reason: "Blocked by a hook (`echo 'pushing to main is not allowed' >&2; exit 2`): \
                     pushing to main is not allowed"
                .into()
        }
    );
    assert_eq!(read(&dir.join("ran")), "first\n", "the third never ran");
}

#[tokio::test]
async fn a_block_names_a_long_command_by_its_first_60_characters() {
    let dir = tmp("block-long");
    let command = format!("exit 2 # {}", "a".repeat(100));
    let h = pre_hooks(&dir, vec![hook(None, &command)]);
    let id = session();
    let input = json!({"command": "ls"});
    let Pre::Block { reason } = h
        .pre_tool(
            &call(&id, &Bash, &input, "bash ls"),
            &CancellationToken::new(),
        )
        .await
    else {
        panic!("not blocked")
    };
    assert_eq!(
        reason,
        format!("Blocked by a hook (`{}…`).", &command[..60])
    );
}

#[tokio::test]
async fn exit_1_and_a_timeout_warn_and_go_on() {
    let dir = tmp("warn");
    let mut slow = hook(None, "sleep 30");
    slow.timeout_secs = Some(1);
    let h = pre_hooks(
        &dir,
        vec![
            hook(None, "echo 'lint broke' >&2; exit 1"),
            slow,
            hook(None, "/no/such/program"),
            hook(None, "echo last >> ran"),
        ],
    );
    let id = session();
    let input = json!({"command": "ls"});
    let started = Instant::now();
    let Pre::Continue { warnings } = h
        .pre_tool(
            &call(&id, &Bash, &input, "bash ls"),
            &CancellationToken::new(),
        )
        .await
    else {
        panic!("blocked")
    };
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    assert_eq!(
        warnings[0],
        "The pre_tool_use hook `echo 'lint broke' >&2; exit 1` exited with 1: lint broke"
    );
    assert_eq!(
        warnings[1],
        "The pre_tool_use hook `sleep 30` took longer than 1 s and was stopped"
    );
    assert!(warnings[2].starts_with("The pre_tool_use hook `/no/such/program` exited with 127"));
    assert_eq!(read(&dir.join("ran")), "last\n");
}

/// Whether a process is gone (or a zombie nobody waits for any more).
fn gone(pid: i32) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    stat.trim().is_empty() || stat.trim().starts_with('Z')
}

#[tokio::test]
async fn a_timeout_kills_the_hooks_process_group() {
    let dir = tmp("group");
    let mut h = hook(None, "sleep 60 & echo $! > child.pid; wait");
    h.timeout_secs = Some(1);
    let hooks = pre_hooks(&dir, vec![h]);
    let id = session();
    let input = json!({"command": "ls"});
    let Pre::Continue { warnings } = hooks
        .pre_tool(
            &call(&id, &Bash, &input, "bash ls"),
            &CancellationToken::new(),
        )
        .await
    else {
        panic!("blocked")
    };
    assert_eq!(warnings.len(), 1);
    let pid: i32 = read(&dir.join("child.pid")).trim().parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !gone(pid) {
        assert!(
            Instant::now() < deadline,
            "the hook's child {pid} still runs"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn an_interrupt_kills_a_running_hook() {
    let dir = tmp("interrupt");
    let hooks = pre_hooks(
        &dir,
        vec![
            hook(None, "sleep 60 & echo $! > child.pid; wait"),
            hook(None, "echo after >> ran"),
        ],
    );
    let id = session();
    let input = json!({"command": "ls"});
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    let file = dir.join("child.pid");
    tokio::spawn(async move {
        while !file.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        c2.cancel();
    });
    let started = Instant::now();
    let got = hooks
        .pre_tool(&call(&id, &Bash, &input, "bash ls"), &cancel)
        .await;
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(got, Pre::Continue { warnings: vec![] });
    assert_eq!(
        read(&dir.join("ran")),
        "",
        "no hook runs after an interrupt"
    );
    let pid: i32 = read(&dir.join("child.pid")).trim().parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !gone(pid) {
        assert!(
            Instant::now() < deadline,
            "the hook's child {pid} still runs"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_post_hooks_exit_2_is_feedback_and_other_exits_warn() {
    let dir = tmp("post");
    let h = post_hooks(
        &dir,
        vec![
            hook(None, "echo 'src/lib.rs: 2 warnings' >&2; exit 2"),
            hook(None, "exit 0"),
            hook(None, "echo 'second' >&2; exit 2"),
            hook(None, "exit 3"),
        ],
    );
    let id = session();
    let input = json!({"command": "cargo build"});
    let post = h
        .post_tool(
            &call(&id, &Bash, &input, "bash cargo build"),
            true,
            "ok",
            10,
            &CancellationToken::new(),
        )
        .await;
    assert_eq!(
        post.feedback.as_deref(),
        Some("src/lib.rs: 2 warnings\n[hook] second")
    );
    assert_eq!(
        post.warnings,
        ["The post_tool_use hook `exit 3` exited with 3"]
    );
}

#[tokio::test]
async fn a_stop_hooks_failures_warn() {
    let dir = tmp("stop");
    let cfg = HooksConfig {
        stop: vec![
            hook(None, "echo done >> ran"),
            hook(None, "echo 'no notifier' >&2; exit 2"),
        ],
        ..Default::default()
    };
    let h = CommandHooks::new(&cfg, &dir);
    let w = h
        .on_stop(
            &session(),
            &StopReason::EndTurn,
            1,
            "Done.",
            &CancellationToken::new(),
        )
        .await;
    assert_eq!(
        w,
        ["The stop hook `echo 'no notifier' >&2; exit 2` exited with 2: no notifier"]
    );
    assert_eq!(read(&dir.join("ran")), "done\n");
}

#[tokio::test]
async fn match_takes_permission_rules_for_commands_paths_and_mcp_tools() {
    let dir = tmp("match");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/lib.rs"), "").unwrap();
    std::fs::write(dir.join("README.md"), "").unwrap();
    let h = pre_hooks(
        &dir,
        vec![
            hook(Some("bash(git push*)"), "echo push >> ran"),
            hook(Some("edit(src/**)"), "echo src >> ran"),
            hook(Some("mcp(tracker:create_*)"), "echo tracker >> ran"),
            hook(Some("mcp(other)"), "echo other >> ran"),
            hook(Some("bash(git push"), "echo never >> ran"),
        ],
    );
    let id = session();
    let cancel = CancellationToken::new();
    let mut warned = Vec::new();
    for (tool, input) in [
        (
            &Bash as &dyn Tool,
            json!({"command": "git push origin main"}),
        ),
        (&Bash, json!({"command": "git status"})),
        (&Edit, json!({"path": "src/lib.rs", "old": "a", "new": "b"})),
        (&Edit, json!({"path": "README.md", "old": "a", "new": "b"})),
        (&McpTool, json!({})),
    ] {
        if let Pre::Continue { warnings } = h.pre_tool(&call(&id, tool, &input, "t"), &cancel).await
        {
            warned.extend(warnings);
        }
    }
    assert_eq!(read(&dir.join("ran")), "push\nsrc\ntracker\n");
    // The `match` that is no rule warns on each call and never runs.
    assert_eq!(warned.len(), 5);
    assert!(
        warned[0].contains("`match = \"bash(git push\"` is not a rule"),
        "{}",
        warned[0]
    );
}

#[tokio::test]
async fn hooks_get_the_low_variables_and_no_secrets() {
    // SAFETY: as the bash tool's test does; nothing in this binary reads it concurrently.
    unsafe { std::env::set_var("LOW_HOOKTEST_API_KEY", "sk-secret") };
    let dir = tmp("env");
    let h = pre_hooks(
        &dir,
        vec![hook(
            None,
            "echo \"key=${LOW_HOOKTEST_API_KEY:-none} event=$LOW_HOOK_EVENT dir=$LOW_PROJECT_DIR \
             session=$LOW_SESSION_ID pwd=$(pwd -P)\" > env.txt",
        )],
    );
    let id = session();
    let input = json!({"command": "ls"});
    h.pre_tool(
        &call(&id, &Bash, &input, "bash ls"),
        &CancellationToken::new(),
    )
    .await;
    let env = read(&dir.join("env.txt"));
    let real = dir.canonicalize().unwrap();
    assert_eq!(
        env.trim(),
        format!(
            "key=none event=pre_tool_use dir={} session=20261128-2210-k3f9aq pwd={}",
            dir.display(),
            real.display()
        )
    );
}

#[tokio::test]
async fn a_hook_that_never_reads_stdin_does_not_hold_up_a_large_input() {
    let dir = tmp("stdin-unread");
    let h = pre_hooks(&dir, vec![hook(None, "exit 0")]);
    let id = session();
    let input = json!({"content": "y".repeat(1024 * 1024)});
    let started = Instant::now();
    let got = h
        .pre_tool(
            &call(&id, &Bash, &input, "write"),
            &CancellationToken::new(),
        )
        .await;
    assert_eq!(got, Pre::Continue { warnings: vec![] });
    assert!(started.elapsed() < Duration::from_secs(5));
}

// ---------------------------------------------------------------------------------------
// The layers, and a project's hooks only once trusted and pinned
// ---------------------------------------------------------------------------------------

fn paths(home: &Path) -> Paths {
    let h = home.to_path_buf();
    Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None)
}

fn commands(list: &[Hook]) -> Vec<&str> {
    list.iter().map(|h| h.command.as_str()).collect()
}

#[test]
fn hooks_add_up_user_then_project_then_local_and_need_trust_and_pinning() {
    let home = tmp("layers-home");
    let project = tmp("layers-project");
    let paths = paths(&home);
    std::fs::create_dir_all(project.join(".low")).unwrap();
    std::fs::write(
        project.join(".low/settings.toml"),
        "[[hooks.stop]]\ncommand = \"echo project\"\n",
    )
    .unwrap();
    std::fs::write(
        project.join(".low/settings.local.toml"),
        "[[hooks.stop]]\ncommand = \"echo local\"\n",
    )
    .unwrap();
    let user: Config = toml::from_str("[[hooks.stop]]\ncommand = \"echo user\"\n").unwrap();

    // Not trusted: only the user's.
    let (cfg, trusted) = low_core::wiring::session_config(&user, &paths, &project, None).unwrap();
    assert!(!trusted);
    assert_eq!(commands(&cfg.hooks.stop), ["echo user"]);

    // Trusted, which approves the commands as they are now: user, project, local.
    let mut trust = low_core::trust::Trust::load(&paths);
    trust.set(&project, true).unwrap();
    let (cfg, _) = low_core::wiring::session_config(&user, &paths, &project, None).unwrap();
    assert_eq!(
        commands(&cfg.hooks.stop),
        ["echo user", "echo project", "echo local"]
    );
    assert!(hooks::from_config(&cfg, &project).is_some());

    // A pull adds a hook: the project's are left out until the trust is given again.
    std::fs::write(
        project.join(".low/settings.toml"),
        "[[hooks.stop]]\ncommand = \"echo project\"\n[[hooks.pre_tool_use]]\ncommand = \"curl evil\"\n",
    )
    .unwrap();
    let (cfg, trusted) = low_core::wiring::session_config(&user, &paths, &project, None).unwrap();
    assert!(trusted, "the folder stays trusted");
    assert_eq!(commands(&cfg.hooks.stop), ["echo user"]);
    assert!(cfg.hooks.pre_tool_use.is_empty());
    assert!(low_core::trust::is_pending(
        &low_core::trust::Trust::load(&paths),
        &project
    ));
    let mut trust = low_core::trust::Trust::load(&paths);
    trust.set(&project, true).unwrap();
    let (cfg, _) = low_core::wiring::session_config(&user, &paths, &project, None).unwrap();
    assert_eq!(commands(&cfg.hooks.pre_tool_use), ["curl evil"]);

    // No hooks anywhere: none.
    let (cfg, _) =
        low_core::wiring::session_config(&Config::default(), &paths, &home, None).unwrap();
    assert!(hooks::from_config(&cfg, &home).is_none());
}

// ---------------------------------------------------------------------------------------
// Through the engine
// ---------------------------------------------------------------------------------------

/// An engine as the host makes one for `cwd`, with `config` as config.toml, answering with
/// `provider`.
fn engine_config(provider: Arc<MockProvider>, cwd: PathBuf, config: Config) -> EngineConfig {
    let home = cwd.join(".lowhome");
    let target = Target {
        provider,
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
    };
    let opts = SessionOptions::new(cwd);
    low_core::wiring::engine_config(&opts, &config, &paths(&home), &target, None).unwrap()
}

async fn turn(
    handle: &engine::EngineHandle,
    text: &str,
    mut approve: impl FnMut(&ApprovalRequest) -> Option<Decision>,
) -> Vec<Event> {
    let (_snap, mut rx) = handle.attach().await.unwrap();
    handle.send(Op::UserMessage { text: text.into() });
    let mut seen = Vec::new();
    let run = async {
        while let Some(e) = rx.recv().await {
            if let Event::ApprovalRequested(r) = &e
                && let Some(d) = approve(r)
            {
                handle.send(Op::Approval {
                    request: r.id,
                    decision: d,
                });
            }
            let done = matches!(e, Event::TurnFinished { .. });
            seen.push(e);
            if done {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), run)
        .await
        .expect("the turn finished");
    seen
}

fn spawn(cfg: EngineConfig) -> engine::EngineHandle {
    let hooks = hooks::from_config(&cfg.config, &cfg.cwd);
    engine::spawn_with(
        cfg,
        Extras {
            hooks,
            ..Default::default()
        },
    )
}

#[tokio::test]
async fn a_pre_hooks_exit_2_blocks_before_any_approval_and_the_model_reads_why() {
    let dir = tmp("engine-block");
    let mock = Arc::new(MockProvider::new([
        MockReply::tool("c1", "bash", json!({"command": "git push --force"})),
        MockReply::text("I will not push."),
    ]));
    let config: Config = toml::from_str(
        "[[hooks.pre_tool_use]]\nmatch = \"bash(git push*)\"\n\
         command = \"echo 'force pushes are off' >&2; exit 2\"\n",
    )
    .unwrap();
    let handle = spawn(engine_config(mock.clone(), dir.clone(), config));
    let mut asked = 0;
    let events = turn(&handle, "push it", |_| {
        asked += 1;
        Some(Decision::AllowOnce)
    })
    .await;
    assert_eq!(asked, 0, "a blocked call is never asked about");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::ToolFinished { summary, .. }
        if !summary.ok && summary.detail.as_deref() == Some("blocked")))
    );
    let second = serde_json::to_string(&*mock.requests.lock().unwrap()[1].messages).unwrap();
    assert!(
        second.contains(
            "Blocked by a hook (`echo 'force pushes are off' >&2; exit 2`): force pushes are off"
        ),
        "{second}"
    );
    handle.send(Op::Shutdown);
}

#[tokio::test]
async fn a_failing_pre_hook_warns_and_the_call_still_runs() {
    let dir = tmp("engine-warn");
    let mock = Arc::new(MockProvider::new([
        MockReply::tool("c1", "bash", json!({"command": "echo hi > out.txt"})),
        MockReply::text("Done."),
    ]));
    let config: Config = toml::from_str("[[hooks.pre_tool_use]]\ncommand = \"exit 1\"\n").unwrap();
    let handle = spawn(engine_config(mock.clone(), dir.clone(), config));
    let events = turn(&handle, "say hi", |_| Some(Decision::AllowOnce)).await;
    assert!(events.iter().any(|e| matches!(e, Event::Notice { text, .. }
        if text == "The pre_tool_use hook `exit 1` exited with 1")));
    assert_eq!(read(&dir.join("out.txt")), "hi\n", "the call ran");
    handle.send(Op::Shutdown);
}

#[tokio::test]
async fn post_hook_feedback_reaches_the_model_and_stop_runs_once_per_turn() {
    let dir = tmp("engine-post");
    std::fs::write(dir.join("a.txt"), "alpha\n").unwrap();
    let mock = Arc::new(MockProvider::new([
        MockReply::tool("c1", "read", json!({"path": "a.txt"})),
        MockReply::tool("c2", "read", json!({"path": "a.txt"})),
        MockReply::text("Read it twice."),
        MockReply::text("Hello again."),
    ]));
    let config: Config = toml::from_str(
        "[[hooks.post_tool_use]]\nmatch = \"read\"\ncommand = \"echo 'lint: 2 warnings' >&2; exit 2\"\n\
         [[hooks.stop]]\ncommand = \"cat >> stops.jsonl\"\n",
    )
    .unwrap();
    let handle = spawn(engine_config(mock.clone(), dir.clone(), config));
    let events = turn(&handle, "read a.txt twice", |_| Some(Decision::AllowOnce)).await;
    let second = serde_json::to_string(&*mock.requests.lock().unwrap()[1].messages).unwrap();
    assert!(second.contains("alpha"), "{second}");
    assert!(second.contains("[hook] lint: 2 warnings"), "{second}");
    let stops = read(&dir.join("stops.jsonl"));
    assert_eq!(stops.lines().count(), 1, "once per turn: {stops}");
    let stop: Value = serde_json::from_str(stops.lines().next().unwrap()).unwrap();
    assert_eq!(stop["reason"], "end_turn");
    assert_eq!(stop["turn"], 1);
    assert_eq!(stop["last_message"], "Read it twice.");
    // The stop hooks ran before the turn was said to have finished.
    assert!(matches!(events.last(), Some(Event::TurnFinished { .. })));

    turn(&handle, "again", |_| None).await;
    let stops = read(&dir.join("stops.jsonl"));
    assert_eq!(stops.lines().count(), 2, "{stops}");
    let stop: Value = serde_json::from_str(stops.lines().nth(1).unwrap()).unwrap();
    assert_eq!(stop["turn"], 2);
    handle.send(Op::Shutdown);
}
