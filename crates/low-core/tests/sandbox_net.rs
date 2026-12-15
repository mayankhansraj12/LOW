//! The network allowlist inside the real sandbox (plan-windows-shell 2.5, lane K2): the
//! battery's allowlist probe verifies on Seatbelt (macOS) and bubblewrap (Linux, the
//! `sandbox-bwrap` job); Landlock and Windows refuse it with their words; nothing listens
//! before the first sandboxed command; a command reaches an allowed address only through
//! the proxy, and a new one is asked about and refused. Everything stays on 127.0.0.1.
//!
//! Skipped where this computer has no mechanism, unless `LOW_SANDBOX_REQUIRE=1` (CI).

use low_core::config::{Config, Paths};
use low_core::sandbox::{self, Session};
use low_types::{NetMode, SandboxKind, SandboxState, SandboxStatus};
use std::path::PathBuf;
use std::process::ExitCode;

/// The probe's side, and bubblewrap's relay before it: inside the sandbox this binary is
/// started with `probe_entry --exact`.
#[test]
fn probe_entry() {
    if let Some(code) = sandbox::shim_child().or_else(sandbox::probe_child) {
        std::process::exit(if code == ExitCode::SUCCESS { 0 } else { 1 });
    }
}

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
        "low-sbnet-{tag}-{}-{}",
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

fn config(domains: &[String]) -> Config {
    let mut c = Config::default();
    c.sandbox.enabled = true;
    c.sandbox.set_net(NetMode::Allowlist);
    c.sandbox.allow_domains = domains.to_vec();
    c
}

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

/// The words a mechanism that cannot hold commands to the proxy refuses with.
fn refusal(kind: SandboxKind) -> Option<&'static str> {
    match kind {
        SandboxKind::Landlock => Some(sandbox::ALLOWLIST_LANDLOCK),
        SandboxKind::Restricted => Some(sandbox::ALLOWLIST_WINDOWS),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_allowlist_probe_verifies_or_is_refused_with_words() {
    let _g = setup().await;
    let (paths, d) = home("battery");
    let cfg = config(&[]);
    let s = sandbox::check(&cfg, &paths).await;
    if usable(&s).is_none() {
        return;
    }
    println!("{}", show(&s));
    assert_eq!(s.net, Some(NetMode::Allowlist));
    assert!(!s.network, "no direct network");
    assert!(
        sandbox::summary(&s).ends_with("network allowlist"),
        "{}",
        show(&s)
    );
    if let Some(words) = refusal(s.kind) {
        assert_eq!(s.state, SandboxState::Failed, "{}", show(&s));
        let p = s.probes.iter().find(|p| p.name == "allowlist").unwrap();
        assert_eq!(p.detail.as_deref(), Some(words));
        let Session::Refuse(why) = sandbox::for_session(&cfg, &paths, &d, &d.join("s"), &[]) else {
            panic!("refused");
        };
        assert!(why.contains(words), "{why}");
        return;
    }
    assert_eq!(s.state, SandboxState::Verified, "{}", show(&s));
    let names: Vec<&str> = s.probes.iter().map(|p| p.name.as_str()).collect();
    for want in [
        "runs",
        "network_refused",
        "allowlist_reached",
        "allowlist_refused",
        "write_outside_refused",
        "kill_works",
    ] {
        assert!(names.contains(&want), "{want} in {names:?}");
    }
    assert!(!names.contains(&"network_allowed"));
}

/// A command inside the sandbox, with the proxy (unix: `/bin/sh` and curl).
#[cfg(unix)]
mod through_the_proxy {
    use super::*;
    use low_core::netproxy::DomainAnswer;
    use std::ffi::OsStr;
    use std::io::{Read, Write};
    use std::path::Path;
    use std::time::Duration;

    /// A web server on 127.0.0.1 that answers `hello` to every request.
    fn web() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                std::thread::spawn(move || {
                    let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buf = [0u8; 4096];
                    let _ = c.read(&mut buf);
                    let _ = c.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
                    );
                });
            }
        });
        port
    }

    /// A port nothing listens on.
    fn closed_port() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    }

    async fn sh(sb: &sandbox::Sandbox, dir: &Path, cmd: &str) -> (String, Option<i32>) {
        let mut c = sb
            .command(
                OsStr::new("/bin/sh"),
                &[OsStr::new("-c"), OsStr::new(cmd)],
                dir,
            )
            .expect("the sandbox wraps the command");
        c.stdin(std::process::Stdio::null());
        let out = tokio::time::timeout(Duration::from_secs(60), c.output())
            .await
            .expect("the command ends")
            .expect("the command starts");
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        (text, out.status.code())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn commands_reach_the_network_only_through_the_proxy() {
        let curl = Path::new("/usr/bin/curl");
        if !curl.exists() {
            eprintln!("skipped: no /usr/bin/curl");
            return;
        }
        let _g = setup().await;
        let (paths, d) = home("cmd");
        let port = web();
        let closed = closed_port();
        let cfg = config(&[format!("127.0.0.1:{port}")]);
        let s = sandbox::check(&cfg, &paths).await;
        if usable(&s).is_none() || refusal(s.kind).is_some() {
            return;
        }
        assert_eq!(s.state, SandboxState::Verified, "{}", show(&s));
        let project = d.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let Session::Wrapped(sb) = sandbox::for_session(&cfg, &paths, &project, &d.join("s"), &[])
        else {
            panic!("wrapped");
        };
        sb.ready().await.unwrap();
        assert!(
            sb.proxy().endpoint().is_none(),
            "nothing listens before the first sandboxed command"
        );
        let mut asks = sb.proxy().take_asks().expect("the allowlist asks");

        // Through the proxy (curl reads http_proxy): the allowed address answers.
        let (out, code) = sh(
            &sb,
            &project,
            &format!("curl -sS --max-time 20 http://127.0.0.1:{port}/"),
        )
        .await;
        assert!(out.contains("hello"), "{out}");
        assert_eq!(code, Some(0), "{out}");
        let ep = sb
            .proxy()
            .endpoint()
            .expect("listening since the first command");
        let (out, _) = sh(&sb, &project, "echo $HTTPS_PROXY $ALL_PROXY").await;
        assert!(
            out.contains(&format!(
                "http://127.0.0.1:{} socks5h://127.0.0.1:{}",
                ep.port, ep.port
            )),
            "{out}"
        );

        // Directly: the sandbox refuses it, and the result says why.
        let (out, code) = sh(
            &sb,
            &project,
            &format!("curl -sS --max-time 5 --noproxy '*' http://127.0.0.1:{port}/"),
        )
        .await;
        assert!(!out.contains("hello"), "{out}");
        assert_ne!(code, Some(0), "{out}");
        assert_eq!(sb.hint(&out, code), Some(sandbox::ALLOWLIST_HINT), "{out}");

        // Another address, during a foreground command: asked, denied, 403, and named.
        let fg = sb
            .foreground("call-1", "bash curl")
            .expect("allowlist mode");
        let answer = tokio::spawn(async move {
            let ask = asks.recv().await.expect("an ask");
            let domain = ask.domain.clone();
            ask.reply.send(DomainAnswer::Deny).unwrap();
            domain
        });
        let (out, _) = sh(
            &sb,
            &project,
            &format!(
                "curl -sS --max-time 40 -o /dev/null -w '%{{http_code}}' http://127.0.0.1:{closed}/"
            ),
        )
        .await;
        assert!(out.contains("403"), "{out}");
        assert_eq!(answer.await.unwrap(), format!("127.0.0.1:{closed}"));
        assert_eq!(
            fg.note(),
            Some(format!(
                "[sandbox] The allowlist blocked: 127.0.0.1:{closed}."
            ))
        );
    }
}
