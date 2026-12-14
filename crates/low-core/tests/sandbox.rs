//! The OS sandbox for real (plan 4.4 and 5.2 SANDBOX): the probe battery, deliberately
//! loosened profiles, the cache, and `bash` inside the sandbox.
//!
//! Each test is skipped where this computer has no mechanism, unless
//! `LOW_SANDBOX_REQUIRE=1` (CI), which makes a missing one a failure. The probe's helper is
//! this test binary: `probe_entry` runs the probe when `LOW_SANDBOX_PROBE` is set.

use low_core::config::{Config, Paths};
use low_core::permissions::AutoBasis;
use low_core::sandbox::{self, Session};
use low_core::tools::{Bash, Tool, ToolCx, ToolState};
use low_types::{SandboxState, SandboxStatus};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

/// The probe's side: inside the sandbox, this binary is started with
/// `probe_entry --exact` and the probe's spec in the environment.
#[test]
fn probe_entry() {
    if let Some(code) = sandbox::probe_child() {
        std::process::exit(if code == ExitCode::SUCCESS { 0 } else { 1 });
    }
}

/// One test at a time: the loosened profile and the helper are process-wide.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn setup() -> tokio::sync::MutexGuard<'static, ()> {
    let g = ONE.lock().await;
    sandbox::set_probe_helper(
        std::env::current_exe().unwrap(),
        [
            "probe_entry",
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "-q",
        ]
        .map(String::from)
        .to_vec(),
    );
    sandbox::loosen_for_tests(None);
    g
}

fn home(tag: &str) -> (Paths, PathBuf) {
    let d = std::env::temp_dir().join(format!(
        "low-sandbox-it-{tag}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(&d).unwrap();
    let d = low_types::fs::canonicalize(&d).unwrap();
    let h = d.clone();
    (
        Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.join("home")), None),
        d,
    )
}

fn config(network: bool) -> Config {
    let mut c = Config::default();
    c.sandbox.enabled = true;
    c.sandbox.network = network;
    c
}

/// `None` (skip) where there is no mechanism and CI does not require one.
fn usable(s: &SandboxStatus) -> Option<()> {
    if s.state == SandboxState::Unavailable {
        assert!(
            std::env::var("LOW_SANDBOX_REQUIRE").is_err(),
            "LOW_SANDBOX_REQUIRE is set but there is no sandbox: {s:?}"
        );
        eprintln!("skipped: {}", s.reason.as_deref().unwrap_or("no sandbox"));
        return None;
    }
    Some(())
}

fn landlock(s: &SandboxStatus) -> bool {
    s.kind == low_types::SandboxKind::Landlock
}

fn show(s: &SandboxStatus) -> String {
    let mut out = format!("{}\n", sandbox::summary(s));
    for p in &s.probes {
        out.push_str(&format!(
            "  {} {}{}\n",
            if p.ok { "ok  " } else { "FAIL" },
            p.name,
            p.detail
                .as_deref()
                .map(|d| format!(" ({d})"))
                .unwrap_or_default()
        ));
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn the_battery_passes_with_the_network_off_and_on() {
    let _g = setup().await;
    for network in [false, true] {
        let (paths, _) = home("battery");
        let cfg = config(network);
        let s = sandbox::check(&cfg, &paths).await;
        if usable(&s).is_none() {
            return;
        }
        println!("{}", show(&s));
        assert_eq!(s.state, SandboxState::Verified, "{}", show(&s));
        assert!(s.auto && s.enabled && s.network == network);
        let names: Vec<&str> = s.probes.iter().map(|p| p.name.as_str()).collect();
        let mut want = vec![
            "runs",
            "write_inside",
            "write_outside_refused",
            "symlink_refused",
            "rename_out_refused",
            "read_system",
            if network {
                "network_allowed"
            } else {
                "network_refused"
            },
            "child_inherits",
            "kill_works",
        ];
        if !landlock(&s) {
            want.extend(["read_denied", "protected_refused"]);
        }
        if cfg!(target_os = "linux") {
            want.push("escape_refused");
        }
        if cfg!(target_os = "macos") {
            want.extend([
                "apple_events_refused",
                "launch_services_refused",
                "keychain_refused",
            ]);
        }
        for w in want {
            assert!(names.contains(&w), "{w} in {names:?}");
        }
        // The cache answers now, and auto mode rests on it.
        let before = sandbox::probe_runs();
        assert_eq!(sandbox::status(&cfg, &paths).state, SandboxState::Verified);
        assert_eq!(sandbox::auto_basis(&cfg, &paths, false), AutoBasis::Sandbox);
        let dir = std::env::temp_dir();
        assert!(matches!(
            sandbox::for_session(&cfg, &paths, &dir, &dir.join("s"), &[]),
            Session::Wrapped(_)
        ));
        assert_eq!(
            sandbox::probe_runs(),
            before,
            "a cache hit starts no process"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_loosened_profile_fails_its_probe_and_commands_are_refused() {
    let _g = setup().await;
    let (paths, _) = home("probe-kind");
    let s = sandbox::check(&config(false), &paths).await;
    if usable(&s).is_none() {
        return;
    }
    let mut holes = vec!["write_outside_refused", "network_refused"];
    if !landlock(&s) {
        holes.extend(["read_denied", "protected_refused"]);
    }
    for hole in holes {
        let (paths, d) = home("loose");
        let cfg = config(false);
        sandbox::loosen_for_tests(Some(hole));
        let s = sandbox::check(&cfg, &paths).await;
        assert_eq!(s.state, SandboxState::Failed, "{hole}: {}", show(&s));
        assert!(!s.auto);
        let p = s.probes.iter().find(|p| p.name == hole).expect(hole);
        assert!(!p.ok, "{hole} must fail: {}", show(&s));
        assert_eq!(sandbox::auto_basis(&cfg, &paths, false), AutoBasis::None);
        let Session::Refuse(why) = sandbox::for_session(&cfg, &paths, &d, &d.join("session"), &[])
        else {
            panic!("{hole}: refused");
        };
        assert!(why.contains("The sandbox check failed"), "{why}");
        assert!(why.contains(hole), "{why}");
        sandbox::loosen_for_tests(None);
    }
}

fn cx(dir: &Path, sb: Option<Arc<sandbox::Sandbox>>) -> ToolCx {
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
        call_id: "t1".into(),
        live: None,
        sandbox: sb,
    }
}

async fn bash(c: &ToolCx, command: &str) -> String {
    match Bash.run(json!({ "command": command }), c).await {
        Ok(o) => o.text,
        Err(e) => format!("error: {e}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn bash_runs_inside_the_sandbox() {
    let _g = setup().await;
    let (paths, d) = home("bash");
    let cfg = config(false);
    let project = d.join("project");
    std::fs::create_dir_all(project.join(".low")).unwrap();
    std::fs::write(project.join(".low/settings.toml"), "x = 1\n").unwrap();
    let session = d.join("session");
    // Not checked yet: the first command waits for the battery.
    let before = sandbox::probe_runs();
    let Session::Wrapped(sb) = sandbox::for_session(&cfg, &paths, &project, &session, &[]) else {
        let s = sandbox::status(&cfg, &paths);
        if usable(&s).is_none() {
            return;
        }
        panic!("wrapped: {s:?}");
    };
    sb.ready().await.unwrap();
    assert!(sandbox::probe_runs() > before, "ready ran the battery");
    let s = sandbox::status(&cfg, &paths);
    let c = cx(&project, Some(sb.clone()));

    let out = bash(&c, "echo inside > inside.txt && cat inside.txt").await;
    assert!(out.contains("inside"), "{out}");
    assert!(project.join("inside.txt").exists());

    let away = std::env::home_dir()
        .unwrap()
        .join(format!(".low-sandbox-it-{}", fastrand::u32(..)));
    let out = bash(&c, &format!("echo x > '{}'", away.display())).await;
    let written = away.exists();
    let _ = std::fs::remove_file(&away);
    assert!(!written, "wrote outside: {out}");
    assert!(out.contains("[exit code"), "{out}");
    assert!(out.ends_with(sandbox::HINT), "{out}");

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let out = bash(&c, &format!("echo hi > /dev/tcp/127.0.0.1/{port}")).await;
    assert!(listener.accept().is_err(), "connected: {out}");
    assert!(out.ends_with(sandbox::HINT), "{out}");

    if !landlock(&s) {
        let out = bash(&c, "echo y >> .low/settings.toml").await;
        assert!(out.contains("[exit code"), "{out}");
        assert_eq!(
            std::fs::read_to_string(project.join(".low/settings.toml")).unwrap(),
            "x = 1\n"
        );
        if let Some(ssh) = std::env::home_dir().map(|h| h.join(".ssh"))
            && ssh.is_dir()
            && std::fs::read_dir(&ssh).is_ok_and(|mut e| e.next().is_some())
        {
            let out = bash(&c, "ls ~/.ssh | wc -l").await;
            assert!(
                out.contains("Operation not permitted") || out.trim().starts_with('0'),
                "~/.ssh was listed: {out}"
            );
        }
    }

    // Approved `outside_sandbox` runs as v0.1 did: the network is there.
    let out = Bash
        .run(
            json!({"command": format!("echo hi > /dev/tcp/127.0.0.1/{port}"), "outside_sandbox": true}),
            &c,
        )
        .await
        .unwrap()
        .text;
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(listener.accept().is_ok(), "outside the sandbox: {out}");

    // TMPDIR is the canonical temporary folder, which is writable.
    let out = bash(
        &c,
        "echo t > \"$TMPDIR/low-sb-$$\" && rm \"$TMPDIR/low-sb-$$\" && echo tmp-ok",
    )
    .await;
    assert!(out.contains("tmp-ok"), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_key_checks_again() {
    let _g = setup().await;
    let (paths, d) = home("rekey");
    let cfg = config(false);
    let s = sandbox::check(&cfg, &paths).await;
    if usable(&s).is_none() {
        return;
    }
    assert_eq!(s.state, SandboxState::Verified, "{}", show(&s));
    // Another probe helper (as after an update of LOW) is another key.
    let copy = d.join("helper");
    std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
    sandbox::set_probe_helper(
        copy,
        [
            "probe_entry",
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "-q",
        ]
        .map(String::from)
        .to_vec(),
    );
    assert_eq!(sandbox::status(&cfg, &paths).state, SandboxState::Checking);
    assert_eq!(sandbox::auto_basis(&cfg, &paths, false), AutoBasis::None);
    let before = sandbox::probe_runs();
    let Session::Wrapped(sb) = sandbox::for_session(&cfg, &paths, &d, &d.join("s"), &[]) else {
        panic!("wrapped");
    };
    sb.ready().await.unwrap();
    assert!(sandbox::probe_runs() > before, "the battery ran again");
    assert_eq!(sandbox::status(&cfg, &paths).state, SandboxState::Verified);
}

#[tokio::test(flavor = "multi_thread")]
async fn off_is_v01_and_the_wrapper_failing_refuses_until_checked_again() {
    let _g = setup().await;
    let (paths, d) = home("off");
    let mut cfg = config(false);
    cfg.sandbox.enabled = false;
    assert!(matches!(
        sandbox::for_session(&cfg, &paths, &d, &d.join("s"), &[]),
        Session::Off
    ));
    let c = cx(&d, None);
    assert!(bash(&c, "echo plain").await.contains("plain"));

    cfg.sandbox.enabled = true;
    let s = sandbox::check(&cfg, &paths).await;
    if usable(&s).is_none() {
        return;
    }
    let Session::Wrapped(sb) = sandbox::for_session(&cfg, &paths, &d, &d.join("s"), &[]) else {
        panic!("wrapped");
    };
    sb.fail("the wrapper did not start (test)");
    let c = cx(&d, Some(sb.clone()));
    let out = bash(&c, "echo never").await;
    assert!(
        out.starts_with("error: The sandbox check failed (runs"),
        "{out}"
    );
    assert_eq!(sandbox::status(&cfg, &paths).state, SandboxState::Failed);
    let s = sandbox::check(&cfg, &paths).await;
    assert_eq!(s.state, SandboxState::Verified);
    assert!(
        bash(&c, "echo again").await.contains("again"),
        "a passing check lets it run"
    );
}
