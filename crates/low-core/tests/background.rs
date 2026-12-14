//! Background commands (plan-windows-shell 2.3): `bash` with `background` starts one in
//! the session's table, `bash_output` reads it (waiting for a pattern or the end),
//! `bash_kill` stops its tree. The ninth is refused, a sub-agent is refused, a rewind and
//! the session's close stop them, hibernation waits while one runs, a command that
//! outlived a crash is stopped when the session opens again (unix), and the user can move
//! a running call to the background.
//!
//! The two tools are not in `registry()` yet (lane FLIP): the tools are built directly,
//! and the engine runs `bash` with `background` whether or not the model was told of it.
//! Every command is written for bash (macOS, Linux) and for cmd (Windows). No network, a
//! temporary `LOW_HOME`.

use low_core::config::{Config, Paths, SamplingProfiles};
use low_core::engine::{EngineConfig, EngineHandle, Extras, spawn_with};
use low_core::permissions::AutoBasis;
use low_core::procs::ProcTable;
use low_core::tools::{Bash, BashKill, BashOutput, Tool, ToolCx, ToolError, ToolState};
use low_providers::mock::{MockProvider, MockReply};
use low_types::{
    Decision, Event, ItemId, ModelRef, Op, PermissionMode, ProcessNode, ProcessState, ProcessStop,
    ProviderKind, ShellChoice,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const PATIENCE: Duration = Duration::from_secs(20);

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "low-bg-{name}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

// ---------------------------------------------------------------------------------------
// Commands for both shells

/// `a` then `b`.
fn then(a: &str, b: &str) -> String {
    if cfg!(windows) {
        // No space before `&`: cmd's `echo` would print it.
        format!("{a}& {b}")
    } else {
        format!("{a}; {b}")
    }
}

/// Wait about `secs` seconds (a child of the shell that holds its pipes).
fn pause(secs: u32) -> String {
    if cfg!(windows) {
        format!("ping -n {} 127.0.0.1 >nul", secs + 1)
    } else {
        format!("sleep {secs}")
    }
}

/// `n` lines `<prefix><i>`.
fn lines(n: u32, prefix: &str) -> String {
    if cfg!(windows) {
        format!("for /L %i in (1,1,{n}) do @echo {prefix}%i")
    } else {
        format!("i=1; while [ $i -le {n} ]; do echo {prefix}$i; i=$((i+1)); done")
    }
}

/// The shell the tools run commands in: bash, or cmd on Windows (whatever `auto` finds).
fn shell() -> Arc<low_core::shell::ShellSpec> {
    if cfg!(windows) {
        Arc::new(low_core::shell::ShellSpec::new(
            low_types::ShellKind::Cmd,
            "cmd.exe",
        ))
    } else {
        Arc::default()
    }
}

fn cx(dir: &Path, procs: Option<Arc<ProcTable>>) -> ToolCx {
    ToolCx {
        cwd: dir.to_path_buf(),
        roots: vec![dir.to_path_buf()],
        spill_dir: dir.join("spill"),
        snapshot_dir: dir.join("snapshots"),
        state: Arc::new(Mutex::new(ToolState::default())),
        cancel: CancellationToken::new(),
        read_lines: 150,
        list_limit: 50,
        call_id: format!("toolu_{}", fastrand::u32(..)),
        live: None,
        sandbox: None,
        shell: shell(),
        procs,
        checkpoint: None,
    }
}

/// Start `command` in the background: its id.
async fn start(c: &ToolCx, command: &str) -> String {
    let out = Bash
        .run(
            json!({"command": command, "background": true, "description": "Run it"}),
            c,
        )
        .await
        .unwrap();
    assert!(
        out.text.starts_with("Started in the background as b"),
        "{}",
        out.text
    );
    assert!(
        out.text.ends_with(
            "Read its output with bash_output, stop it with bash_kill. It ends when this session closes."
        ),
        "{}",
        out.text
    );
    let id = out.text["Started in the background as ".len()..]
        .split(' ')
        .next()
        .unwrap()
        .to_string();
    assert_eq!(
        out.detail.as_deref(),
        Some(format!("started · {id}").as_str())
    );
    id
}

async fn output(c: &ToolCx, input: Value) -> String {
    BashOutput.run(input, c).await.unwrap().text
}

/// Wait until `f` holds.
async fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !f() {
        assert!(Instant::now() < until, "never: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The next process event, within `within`.
async fn next_node(
    rx: &mut mpsc::UnboundedReceiver<Event>,
    within: Duration,
) -> Option<ProcessNode> {
    let until = tokio::time::Instant::now() + within;
    loop {
        match tokio::time::timeout_at(until, rx.recv()).await {
            Ok(Some(Event::Process(n))) => return Some(n),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => return None,
        }
    }
}

/// Whether process `pid` runs (a zombie counts until it is reaped).
fn alive(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};
    let pid = Pid::from_u32(pid);
    let Ok(mut sys) = System::new_with_specifics(RefreshKind::nothing()) else {
        return false;
    };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(pid).is_some()
}

// ---------------------------------------------------------------------------------------
// The tools

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_starts_is_read_and_its_end_is_told() {
    let d = tempdir("read");
    let table = Arc::new(ProcTable::new(8));
    let c = cx(&d, Some(table.clone()));
    let (tx, mut rx) = mpsc::unbounded_channel();
    table.subscribe(tx);
    let command = then(&then("echo ready", &pause(1)), "echo done");
    let id = start(&c, &command).await;
    assert_eq!(id, "b1");
    let started = next_node(&mut rx, PATIENCE).await.expect("told at start");
    assert_eq!(
        (started.id.as_str(), started.state, started.call.as_str()),
        ("b1", ProcessState::Running, c.call_id.as_str())
    );
    assert_eq!(started.label.as_deref(), Some("Run it"));
    assert!(started.pid.is_some() && !started.sandboxed);
    let log = PathBuf::from(started.log.clone().unwrap());
    assert_eq!(log, d.join("spill").join("b1.txt"));

    // Waiting with no pattern waits for the end.
    let text = output(&c, json!({"id": "b1", "wait_ms": 20_000})).await;
    let first = text.lines().next().unwrap();
    assert!(first.starts_with("[b1 · exited 0 · 0:0"), "{text}");
    assert!(text.contains("ready") && text.contains("done"), "{text}");
    assert_eq!(
        output(&c, json!({"id": "b1"})).await.lines().nth(1),
        Some("(no new output)"),
        "read once"
    );
    let node = table.node("b1").unwrap();
    assert_eq!(
        (node.state, node.exit, node.pid),
        (ProcessState::Exited, Some(0), None)
    );
    assert!(node.ended_ms.is_some() && node.lines >= 2);
    assert!(std::fs::read_to_string(&log).unwrap().contains("done"));
    assert!(!table.any_running());
    // It was read to its end: no reminder about it.
    assert!(table.notes(1).is_empty());

    // One that ends unread is told once, with the next request.
    let id = start(&c, &then(&pause(1), "exit 3")).await;
    assert_eq!(id, "b2", "ids are never reused");
    eventually("b2 ends", || !table.any_running()).await;
    let ended = loop {
        let n = next_node(&mut rx, PATIENCE).await.expect("told at its end");
        if n.id == "b2" && !n.running() {
            break n;
        }
    };
    assert_eq!((ended.state, ended.exit), (ProcessState::Failed, Some(3)));
    let notes = table.notes(1);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("Background command b2 (")
            && notes[0].ends_with(") ended with exit code 3."),
        "{notes:?}"
    );
    assert!(table.notes(1).is_empty(), "told once");
    let text = output(&c, json!({"id": "b2"})).await;
    assert!(text.starts_with("[b2 · exit code 3 · 0:0"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_that_ends_at_once_is_a_normal_result() {
    let d = tempdir("at-once");
    let table = Arc::new(ProcTable::new(8));
    let c = cx(&d, Some(table.clone()));
    let out = Bash
        .run(json!({"command": "echo hi", "background": true}), &c)
        .await
        .unwrap();
    assert_eq!(
        out.text, "hi\n[ended at once; not kept in the background]",
        "{}",
        out.text
    );
    assert!(table.nodes().is_empty());
    let out = Bash
        .run(json!({"command": "exit 4", "background": true}), &c)
        .await
        .unwrap();
    assert!(
        out.text
            .ends_with("[exit code 4]\n[ended at once; not kept in the background]"),
        "{}",
        out.text
    );
    // The id went back: the next one kept is b1.
    assert_eq!(start(&c, &pause(5)).await, "b1");
    table.stop_all(ProcessStop::Closed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bash_output_waits_for_a_line_that_matches() {
    let d = tempdir("until");
    let table = Arc::new(ProcTable::new(8));
    let c = cx(&d, Some(table.clone()));
    let command = then(
        &then(&then("echo starting", &pause(1)), "echo listening on 8080"),
        &pause(30),
    );
    start(&c, &command).await;
    let t = Instant::now();
    let text = output(
        &c,
        json!({"id": "b1", "wait_ms": 20_000, "until": "listening on \\d+"}),
    )
    .await;
    assert!(t.elapsed() < Duration::from_secs(15), "it waited it out");
    assert!(text.starts_with("[b1 · running · "), "{text}");
    assert!(text.contains("starting") && text.contains("listening on 8080"));
    assert!(text.ends_with("[matched: listening on 8080]"), "{text}");
    // A line already read does not match again: this waits out its time.
    let t = Instant::now();
    let text = output(
        &c,
        json!({"id": "b1", "wait_ms": 400, "until": "listening"}),
    )
    .await;
    assert!(t.elapsed() >= Duration::from_millis(350));
    assert!(!text.contains("[matched"), "{text}");
    let bad = BashOutput
        .run(json!({"id": "b1", "until": "("}), &c)
        .await
        .unwrap_err();
    assert!(matches!(bad, ToolError::Invalid(_)), "{bad}");
    let none = BashOutput.run(json!({"id": "b9"}), &c).await.unwrap_err();
    assert_eq!(none.to_string(), "there is no background command b9");
    table.stop_all(ProcessStop::Closed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bash_kill_stops_the_command_and_what_it_started() {
    let d = tempdir("kill");
    let table = Arc::new(ProcTable::new(8));
    let c = cx(&d, Some(table.clone()));
    let (tx, mut rx) = mpsc::unbounded_channel();
    table.subscribe(tx);
    // The pause is the shell's child and holds its pipes: the command ends only when the
    // whole tree is gone.
    start(&c, &then("echo up", &pause(60))).await;
    let pid = next_node(&mut rx, PATIENCE).await.unwrap().pid.unwrap();
    let out = BashKill.run(json!({"id": "b1"}), &c).await.unwrap();
    assert_eq!(out.text, "Stopped b1 and everything it started.");
    let stopped = loop {
        let n = next_node(&mut rx, PATIENCE).await.unwrap();
        if !n.running() {
            break n;
        }
    };
    assert_eq!(
        (stopped.state, stopped.why, stopped.pid),
        (ProcessState::Stopped, Some(ProcessStop::Model), None)
    );
    // Its end: both pipes closed and the shell reaped, well before the pause was over.
    let t = Instant::now();
    let ended = next_node(&mut rx, PATIENCE).await.expect("it ended");
    assert_eq!(ended.state, ProcessState::Stopped);
    assert!(t.elapsed() < Duration::from_secs(10));
    eventually("the shell is gone", || !alive(pid)).await;
    let again = BashKill.run(json!({"id": "b1"}), &c).await.unwrap_err();
    assert_eq!(again.to_string(), "b1 is not running (it was stopped)");
    let text = output(&c, json!({"id": "b1", "wait_ms": 10_000})).await;
    assert!(text.starts_with("[b1 · stopped]"), "{text}");
    // The model stopped it: nothing to tell.
    assert!(table.notes(1).is_empty());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_grandchild_that_left_the_pipes_is_stopped_too() {
    let d = tempdir("tree");
    let table = Arc::new(ProcTable::new(8));
    let c = cx(&d, Some(table.clone()));
    start(
        &c,
        "(while :; do echo . >> beat; sleep 0.1; done) >/dev/null 2>&1 & echo started; wait",
    )
    .await;
    let beat = d.join("beat");
    let size = || std::fs::metadata(&beat).map(|m| m.len()).unwrap_or(0);
    eventually("it beats", || size() > 2).await;
    table.stop("b1", ProcessStop::User).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let a = size();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(size(), a, "the grandchild outlived bash_kill");
    let notes = table.notes(1);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].starts_with("The user stopped background command b1 ("));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn output_past_the_cap_is_not_kept_and_a_long_read_gives_its_tail() {
    let d = tempdir("cap");
    let table = Arc::new(ProcTable::new(8));
    let c = cx(&d, Some(table.clone()));
    // Lines of about 100 bytes, more than one read gives.
    let long = "x".repeat(90);
    start(&c, &then(&pause(1), &lines(1000, &format!("{long} ")))).await;
    let text = output(&c, json!({"id": "b1", "wait_ms": 30_000})).await;
    assert!(text.starts_with("[b1 · exited 0"), "{}", &text[..200]);
    let log = d.join("spill").join("b1.txt");
    let second = text.lines().nth(1).unwrap();
    assert!(
        second.starts_with("[… ")
            && second.ends_with(&format!(
                " earlier lines not shown; all of it: {}]",
                log.display()
            )),
        "{second}"
    );
    assert!(text.trim_end().ends_with(&format!("{long} 1000")));
    assert!(text.len() < 40 * 1024);
    let node = table.node("b1").unwrap();
    assert_eq!(node.lines, 1000);

    // Past the cap nothing more is stored; the counters go on.
    table.set_log_cap(2000);
    start(&c, &then(&pause(1), &lines(500, "line "))).await;
    let text = output(&c, json!({"id": "b2", "wait_ms": 30_000})).await;
    assert!(
        text.contains("[output past 2,000 bytes was not kept]"),
        "{text}"
    );
    assert!(!text.contains("line 500"));
    assert!(
        std::fs::metadata(d.join("spill").join("b2.txt"))
            .unwrap()
            .len()
            <= 2000
    );
    assert_eq!(table.node("b2").unwrap().lines, 500);
    assert!(
        table.tail("b2").unwrap().ends_with("line 500\n"),
        "the tail is kept"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quiet_command_sends_nothing_and_a_busy_one_its_counters_once_a_second() {
    let d = tempdir("quiet");
    let table = Arc::new(ProcTable::new(8));
    let c = cx(&d, Some(table.clone()));
    let (tx, mut rx) = mpsc::unbounded_channel();
    table.subscribe(tx);
    start(&c, &pause(30)).await;
    assert!(
        next_node(&mut rx, PATIENCE).await.is_some(),
        "told at start"
    );
    assert!(
        next_node(&mut rx, Duration::from_millis(2500))
            .await
            .is_none(),
        "a quiet command sent something"
    );
    table.stop_all(ProcessStop::Closed);
    while next_node(&mut rx, Duration::from_millis(500))
        .await
        .is_some()
    {}

    // A line every ~100 ms for about 3 s: a few counter updates, not one a line.
    let busy = if cfg!(windows) {
        "for /L %i in (1,1,4) do @(echo tick %i& ping -n 2 127.0.0.1 >nul)".to_string()
    } else {
        "for i in $(seq 1 30); do echo tick $i; sleep 0.1; done".to_string()
    };
    start(&c, &then(&pause(1), &busy)).await;
    let mut updates = 0;
    let t = Instant::now();
    while let Some(n) = next_node(&mut rx, PATIENCE).await {
        if !n.running() {
            break;
        }
        updates += 1;
    }
    let secs = t.elapsed().as_secs() as usize;
    assert!(updates >= 2, "{updates} updates");
    assert!(updates <= secs + 3, "{updates} updates in {secs} s");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ninth_is_refused_and_a_sub_agent_starts_none() {
    let d = tempdir("full");
    let table = Arc::new(ProcTable::new(8));
    let c = cx(&d, Some(table.clone()));
    for i in 1..=8 {
        assert_eq!(start(&c, &pause(60)).await, format!("b{i}"));
    }
    let ninth = Bash
        .run(json!({"command": pause(60), "background": true}), &c)
        .await
        .unwrap_err();
    assert_eq!(
        ninth.to_string(),
        "8 background commands already run in this session; stop one with bash_kill first."
    );
    // The user cannot move one there either.
    assert!(!table.background_call("toolu_nope").unwrap());
    table.stop("b3", ProcessStop::User).unwrap();
    assert_eq!(start(&c, &pause(60)).await, "b9");
    assert_eq!(table.stop_all(ProcessStop::Closed).len(), 8);

    let sub = cx(&d, None);
    let refused = Bash
        .run(json!({"command": "echo hi", "background": true}), &sub)
        .await
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Sub-agents cannot start background commands; run it in the foreground or leave it to the main agent."
    );
    assert!(BashOutput.run(json!({"id": "b1"}), &sub).await.is_err());
    assert!(BashKill.run(json!({"id": "b1"}), &sub).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rewind_stops_the_commands_started_after_its_point() {
    let d = tempdir("rewind");
    let table = Arc::new(ProcTable::new(8));
    let c = cx(&d, Some(table.clone()));
    table.at_item(ItemId(3));
    start(&c, &pause(60)).await;
    table.at_item(ItemId(7));
    start(&c, &pause(60)).await;
    assert_eq!(table.running_after(ItemId(5)), 1);
    assert_eq!(table.running_after(ItemId(2)), 2);
    let stopped = table.stop_after(ItemId(5));
    assert_eq!(stopped.len(), 1);
    assert_eq!(
        (stopped[0].id.as_str(), stopped[0].why),
        ("b2", Some(ProcessStop::Rewind))
    );
    assert!(table.node("b1").unwrap().running());
    let started = table.node("b1").unwrap().started_ms;
    assert!(table.stop_started_after(started).is_empty());
    let stopped = table.stop_started_after(started - 1);
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].id, "b1");
    assert!(!table.any_running());
    // The model is not told of a rewind's stops: the conversation went back.
    assert!(table.notes(1).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_epoch_hears_what_still_runs() {
    let d = tempdir("epoch");
    let table = Arc::new(ProcTable::new(8));
    let c = cx(&d, Some(table.clone()));
    assert!(table.notes(1).is_empty());
    start(&c, &pause(60)).await;
    assert!(table.notes(1).is_empty(), "the same epoch");
    let notes = table.notes(2);
    assert_eq!(notes.len(), 1);
    let line = &notes[0];
    assert!(
        line.starts_with(&format!(
            "Background commands still running: b1 `{}` (started ",
            pause(60)
        )) && line.ends_with(")."),
        "{line}"
    );
    assert!(table.notes(2).is_empty());
    table.stop_all(ProcessStop::Closed);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_that_outlived_a_crash_is_stopped_when_the_session_opens() {
    use std::os::unix::process::CommandExt;
    let d = tempdir("crash");
    let spawn = || {
        std::process::Command::new("sleep")
            .arg("60")
            .process_group(0)
            .spawn()
            .unwrap()
    };
    let mut ours = spawn();
    let mut other = spawn();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    std::fs::create_dir_all(d.join("spill")).unwrap();
    std::fs::write(d.join("spill/b2.txt"), "it ran\n").unwrap();
    let node = |id: &str, pid: u32, started_ms: u64| ProcessNode {
        id: id.into(),
        call: "toolu_1".into(),
        command: "sleep 60".into(),
        state: ProcessState::Running,
        started_ms,
        lines: 1,
        bytes: 7,
        log: Some(d.join(format!("spill/{id}.txt")).display().to_string()),
        pid: Some(pid),
        ..ProcessNode::default()
    };
    // b3's group started an hour before its leader: its pid was reused, it is not ours.
    std::fs::write(d.join("spill/b3.txt"), "").unwrap();
    let saved = json!({
        "next": 3,
        "running": [node("b2", ours.id(), now), node("b3", other.id(), now - 3_600_000)]
    });
    std::fs::write(d.join("procs.json"), saved.to_string()).unwrap();

    let table = ProcTable::open(8, &d);
    let status = tokio::time::timeout(
        PATIENCE,
        tokio::task::spawn_blocking(move || ours.wait().unwrap()),
    )
    .await
    .expect("the group outlived the open")
    .unwrap();
    assert!(!status.success());
    assert!(
        other.try_wait().unwrap().is_none(),
        "someone else's group was stopped"
    );
    let _ = other.kill();
    let _ = other.wait();

    let nodes = table.nodes();
    assert_eq!(nodes.len(), 2);
    assert_eq!(
        (nodes[0].state, nodes[0].why, nodes[0].pid),
        (ProcessState::Stopped, Some(ProcessStop::Crashed), None)
    );
    assert!(!table.any_running());
    assert_eq!(table.notes(1).len(), 2);
    let saved: Value =
        serde_json::from_slice(&std::fs::read(d.join("procs.json")).unwrap()).unwrap();
    assert_eq!(saved["running"], json!([]));
    // Ids go on.
    let c = cx(&d, Some(Arc::new(table)));
    assert_eq!(start(&c, &pause(30)).await, "b4");
    c.procs.as_ref().unwrap().stop_all(ProcessStop::Closed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ids_go_on_across_opens_of_a_session() {
    let d = tempdir("reopen");
    let table = Arc::new(ProcTable::open(8, &d));
    let c = cx(&d, Some(table.clone()));
    assert_eq!(start(&c, &pause(30)).await, "b1");
    let running: Value =
        serde_json::from_slice(&std::fs::read(d.join("procs.json")).unwrap()).unwrap();
    assert_eq!(running["running"][0]["id"], "b1");
    table.stop_all(ProcessStop::Closed);
    eventually("the list is saved", || {
        std::fs::read(d.join("procs.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .is_some_and(|v| v["running"] == json!([]))
    })
    .await;
    let again = Arc::new(ProcTable::open(8, &d));
    assert!(again.nodes().is_empty());
    let c = cx(&d, Some(again.clone()));
    assert_eq!(start(&c, &pause(30)).await, "b2");
    again.stop_all(ProcessStop::Closed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_foreground_limit_comes_from_shell_config() {
    let d = tempdir("limit");
    let c = cx(&d, None);
    let limits = low_core::procs::Limits {
        default_secs: 1,
        max_secs: 2,
    };
    let t = Instant::now();
    let out = low_core::procs::with_limits(limits, Bash.run(json!({"command": pause(30)}), &c))
        .await
        .unwrap();
    assert!(
        out.text.contains("[timed out after 1s; process killed]"),
        "{}",
        out.text
    );
    assert!(!out.text.contains("The longest"), "{}", out.text);
    let out = low_core::procs::with_limits(
        limits,
        Bash.run(json!({"command": pause(30), "timeout_ms": 600_000}), &c),
    )
    .await
    .unwrap();
    assert!(
        out.text.ends_with(
            "[timed out after 2s; process killed] The longest a command may run here is 2 s."
        ),
        "{}",
        out.text
    );
    assert!(t.elapsed() < Duration::from_secs(15));
}

// ---------------------------------------------------------------------------------------
// Through the engine

fn engine_config(provider: Arc<dyn low_providers::Provider>, cwd: &Path) -> EngineConfig {
    let home = cwd.join(".lowhome");
    let mut config = Config::default();
    config.shell.windows = ShellChoice::Cmd;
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
        config,
        paths: Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None),
        headless: false,
        max_steps: 10,
        read_tps: Some(1000.0),
        strict_history: false,
        system_extra: None,
        server: None,
        resume: None,
        pricing: None,
        sandbox_roots: Vec::new(),
    }
}

fn bash_call(id: &str, input: Value) -> MockReply {
    MockReply::tool(id, "bash", input)
}

/// Follow `rx`, approving every ask, until `done` holds for the events so far.
async fn until(
    handle: &EngineHandle,
    rx: &mut mpsc::UnboundedReceiver<Event>,
    seen: &mut Vec<Event>,
    mut done: impl FnMut(&[Event]) -> bool,
) {
    let waited = tokio::time::timeout(PATIENCE, async {
        while !done(seen) {
            let Some(e) = rx.recv().await else { return };
            if let Event::ApprovalRequested(r) = &e {
                handle.send(Op::Approval {
                    request: r.id,
                    decision: Decision::AllowOnce,
                });
            }
            seen.push(e);
        }
    })
    .await;
    assert!(waited.is_ok() && done(seen), "waited in vain: {seen:#?}");
}

fn turns_finished(seen: &[Event]) -> usize {
    seen.iter()
        .filter(|e| matches!(e, Event::TurnFinished { .. }))
        .count()
}

fn process(seen: &[Event], f: impl Fn(&ProcessNode) -> bool) -> Option<ProcessNode> {
    seen.iter().rev().find_map(|e| match e {
        Event::Process(n) if f(n) => Some(n.clone()),
        _ => None,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_session_closing_stops_its_commands_and_the_model_hears_of_an_end() {
    let d = tempdir("engine");
    let provider = Arc::new(MockProvider::new([
        bash_call(
            "toolu_1",
            json!({"command": then("echo serving", &pause(60)), "background": true}),
        ),
        bash_call(
            "toolu_2",
            json!({"command": then(&pause(1), "exit 2"), "background": true}),
        ),
        MockReply::text("Both started."),
        MockReply::text("Noted."),
    ]));
    let handle = spawn_with(engine_config(provider, &d), Extras::default());
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut seen = Vec::new();
    handle.send(Op::user("Start the server"));
    until(&handle, &mut rx, &mut seen, |s| turns_finished(s) == 1).await;
    // A background command's card says how long it goes on.
    let card = seen
        .iter()
        .find_map(|e| match e {
            Event::ApprovalRequested(r) if r.call.id == "toolu_1" => Some(r.clone()),
            _ => None,
        })
        .expect("toolu_1 asked");
    assert!(
        card.risk
            .iter()
            .any(|r| r == low_view::words::BG_APPROVAL_LINE),
        "{card:?}"
    );
    let b1 = process(&seen, |n| n.id == "b1").expect("b1 told");
    assert_eq!(
        (b1.state, b1.call.as_str()),
        (ProcessState::Running, "toolu_1")
    );
    until(&handle, &mut rx, &mut seen, |s| {
        process(s, |n| n.id == "b2" && !n.running()).is_some()
    })
    .await;
    let (snap, _) = handle.attach().await.unwrap();
    assert_eq!(snap.processes.len(), 2);
    assert!(snap.processes[0].running());

    // b2's end rides with the user's next message.
    handle.send(Op::user("And now?"));
    until(&handle, &mut rx, &mut seen, |s| turns_finished(s) == 2).await;
    let (snap, _) = handle.attach().await.unwrap();
    let items = serde_json::to_string(&snap.items).unwrap();
    assert!(
        items.contains(") ended with exit code 2."),
        "the model never heard of b2's end"
    );

    let pid = b1.pid.unwrap();
    handle.send(Op::Shutdown);
    until(&handle, &mut rx, &mut seen, |s| {
        process(s, |n| n.id == "b1" && !n.running()).is_some()
            && s.iter().any(|e| {
                matches!(e, Event::Notice { text, .. } if text == "Stopped 1 background command.")
            })
    })
    .await;
    let b1 = process(&seen, |n| n.id == "b1").unwrap();
    assert_eq!(
        (b1.state, b1.why),
        (ProcessState::Stopped, Some(ProcessStop::Closed))
    );
    handle.closed().await;
    eventually("b1's shell is gone", || !alive(pid)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_user_moves_a_running_call_to_the_background() {
    let d = tempdir("move");
    let provider = Arc::new(MockProvider::new([
        bash_call(
            "toolu_9",
            json!({"command": then("echo early", &pause(60)), "description": "Watch it"}),
        ),
        MockReply::text("It runs on."),
    ]));
    let handle = spawn_with(engine_config(provider, &d), Extras::default());
    let (_snap, mut rx) = handle.attach().await.unwrap();
    let mut seen = Vec::new();
    handle.send(Op::user("Run it"));
    until(&handle, &mut rx, &mut seen, |s| {
        s.iter().any(
            |e| matches!(e, Event::ToolOutput { call, chunk } if call == "toolu_9" && chunk.contains("early")),
        )
    })
    .await;
    // A call that does not run is ignored.
    handle.send(Op::BackgroundCall {
        call: "toolu_1".into(),
    });
    handle.send(Op::BackgroundCall {
        call: "toolu_9".into(),
    });
    until(&handle, &mut rx, &mut seen, |s| turns_finished(s) == 1).await;
    let b1 = process(&seen, |n| n.id == "b1").expect("b1 told");
    assert_eq!(
        (b1.state, b1.call.as_str(), b1.label.as_deref()),
        (ProcessState::Running, "toolu_9", Some("Watch it"))
    );
    let finished = seen
        .iter()
        .find_map(|e| match e {
            Event::ToolFinished { call, summary } if call == "toolu_9" => Some(summary.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(finished.detail.as_deref(), Some("background · b1"));
    let (snap, _) = handle.attach().await.unwrap();
    let items = serde_json::to_string(&snap.items).unwrap();
    assert!(
        items.contains("early\\n[moved to the background as b1 by the user]"),
        "{items}"
    );
    handle.send(Op::StopProcess { id: "b1".into() });
    until(&handle, &mut rx, &mut seen, |s| {
        process(s, |n| n.id == "b1" && n.why == Some(ProcessStop::User)).is_some()
    })
    .await;
    handle.send(Op::Shutdown);
    handle.closed().await;
}

// ---------------------------------------------------------------------------------------
// Through the host: hibernation

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hibernation_waits_while_a_command_runs_and_comes_back_when_it_ends() {
    use low_core::host::{Host, HostConfig};
    use low_core::secrets::MemoryKeyStore;
    use low_core::wiring::{ModelRequest, Target};
    use low_types::OpenSession;

    let home = tempdir("host");
    std::fs::create_dir_all(home.join("config")).unwrap();
    std::fs::write(
        home.join("config/config.toml"),
        "default_model = \"mock/mock-model\"\n\n[shell]\nwindows = \"cmd\"\n",
    )
    .unwrap();
    let model = Arc::new(MockProvider::new([
        bash_call(
            "toolu_1",
            json!({"command": then("echo up", &pause(3)), "background": true}),
        ),
        MockReply::text("Started."),
    ]));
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
    let mut seen = Vec::new();
    a.engine.send(Op::user("Start it"));
    until(&a.engine, &mut rx, &mut seen, |s| turns_finished(s) == 1).await;
    assert!(process(&seen, |n| n.running()).is_some());

    // Nobody views it, and it is idle, but its command runs: it stays awake.
    host.set_viewed(&a.id, false);
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(
        !host.is_hibernating(&a.id),
        "it hibernated with a command running"
    );
    // The command's end lets it hibernate.
    eventually("it hibernates once the command ended", || {
        host.is_hibernating(&a.id)
    })
    .await;
    host.shutdown().await;
    let _ = std::fs::remove_dir_all(&home);
}
