//! Each Windows shell, run the way `bash` runs a command (plan-windows-shell 2.1): through
//! `ShellSpec::command_line` and `proc::spawn`. For every shell found: non-ASCII output
//! round-trips, exit codes 0, 3 and 101 come back, PowerShell's failed statement is 1, a
//! multi-line script, quotes, `&&` where the shell has it, a 40,000-character script, and
//! a kill that stops a grandchild.
//!
//! A shell that is not on this computer is skipped, unless `LOW_SHELL_REQUIRE` names it
//! (`git-bash,pwsh,powershell,cmd`, as CI sets it): then it fails.
#![cfg(windows)]

use low_core::config::ShellConfig;
use low_core::shell::ShellSpec;
use low_types::{ShellChoice, ShellKind};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// The file the helper beats into; the helper does nothing when it is not set.
const BEAT: &str = "LOW_SHELL_TEST_BEAT";

/// Not a test: the grandchild. It beats for at most a minute, so nothing outlives a failed
/// run for long.
#[test]
fn beat_helper() {
    let Some(path) = std::env::var_os(BEAT) else {
        return;
    };
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(b"."));
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "low-shellwin-{name}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `[shell] windows` for `kind`, and its name in `LOW_SHELL_REQUIRE`.
fn choice(kind: ShellKind) -> (ShellChoice, &'static str) {
    match kind {
        ShellKind::GitBash => (ShellChoice::GitBash, "git-bash"),
        ShellKind::Pwsh => (ShellChoice::Pwsh, "pwsh"),
        ShellKind::Powershell => (ShellChoice::Powershell, "powershell"),
        _ => (ShellChoice::Cmd, "cmd"),
    }
}

/// `kind` as LOW resolves it here, with LOW's cache in `cache`; `None` (skip) when it is
/// not installed and not required.
fn shell(kind: ShellKind, cache: &Path) -> Option<ShellSpec> {
    let (windows, name) = choice(kind);
    let cfg = ShellConfig {
        windows,
        ..ShellConfig::default()
    };
    let spec = ShellSpec::resolve(&cfg);
    if spec.kind == kind {
        return Some(spec.with_cache(cache));
    }
    let required = std::env::var("LOW_SHELL_REQUIRE")
        .unwrap_or_default()
        .split(',')
        .any(|s| s.trim().eq_ignore_ascii_case(name));
    assert!(
        !required,
        "LOW_SHELL_REQUIRE names {name}, but it was not found (LOW found {:?} at {})",
        spec.kind,
        spec.program.display()
    );
    eprintln!("skipped: {name} is not installed");
    None
}

struct Ran {
    out: String,
    err: String,
    code: Option<i32>,
}

/// `command` in `spec`, as `bash` runs it, within a minute (PowerShell starts slowly on a
/// runner).
async fn run(spec: &ShellSpec, dir: &Path, command: &str) -> Ran {
    let mut c = spec.command_line(command).command(dir);
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let (child, tree) = low_core::proc::spawn(&mut c).expect("the shell starts");
    let out = tokio::time::timeout(Duration::from_secs(60), child.wait_with_output())
        .await
        .unwrap_or_else(|_| panic!("{:?} did not finish: {command:.200}", spec.kind))
        .unwrap();
    tree.release();
    Ran {
        out: String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        err: String::from_utf8_lossy(&out.stderr).into_owned(),
        code: out.status.code(),
    }
}

/// The commands of each case, per shell.
struct Script {
    echo: fn(&str) -> String,
    exit: fn(i32) -> String,
    /// The last statement a program that ends with this code.
    program_exit: fn(i32) -> String,
    /// A command whose output is `a "b" 'c' C:\x\y`.
    quotes: &'static str,
    /// `&&` between two commands that print `a` and `yes`; `None` where there is none.
    and: Option<&'static str>,
}

fn script(kind: ShellKind) -> Script {
    match kind {
        ShellKind::GitBash => Script {
            echo: |s| format!("echo '{s}'"),
            exit: |n| format!("exit {n}"),
            program_exit: |n| format!("cmd.exe //c exit {n}"),
            quotes: r#"echo "a \"b\" 'c'" 'C:\x\y'"#,
            and: Some("echo a && echo yes"),
        },
        ShellKind::Pwsh | ShellKind::Powershell => Script {
            echo: |s| format!("Write-Output '{s}'"),
            exit: |n| format!("exit {n}"),
            program_exit: |n| format!("cmd.exe /c exit {n}"),
            quotes: r#"Write-Output "a `"b`" 'c' C:\x\y""#,
            and: (kind == ShellKind::Pwsh).then_some("Write-Output a && Write-Output yes"),
        },
        _ => Script {
            echo: |s| format!("echo {s}"),
            exit: |n| format!("exit {n}"),
            program_exit: |n| format!("cmd.exe /c exit {n}"),
            quotes: r#"echo a "b" 'c' C:\x\y"#,
            and: Some("echo a&& echo yes"),
        },
    }
}

async fn every_case(kind: ShellKind) {
    let dir = tempdir("cases");
    let Some(spec) = shell(kind, &dir.join("cache")) else {
        return;
    };
    let s = script(kind);
    let name = spec.name();

    // Non-ASCII output round-trips. Not in cmd: it runs without a console (no shared
    // console, plan-windows-shell 1.1), so `chcp 65001` cannot switch its code page and
    // its output follows the system's (docs/permissions.md says so).
    let text = if kind == ShellKind::Cmd {
        "hello world"
    } else {
        "héllo wörld ✓ 日本"
    };
    let r = run(&spec, &dir, &(s.echo)(text)).await;
    assert_eq!(r.out.trim_end(), text, "{name}: {}", r.err);
    assert_eq!(r.code, Some(0), "{name}: {}", r.err);

    // Exit codes, from the shell and from a program.
    for n in [0, 3, 101] {
        let r = run(&spec, &dir, &(s.exit)(n)).await;
        assert_eq!(r.code, Some(n), "{name}: exit {n}: {}", r.err);
        let r = run(&spec, &dir, &(s.program_exit)(n)).await;
        assert_eq!(r.code, Some(n), "{name}: a program's {n}: {}", r.err);
    }

    // PowerShell: a cmdlet's error that does not stop the script ends with 1, also when a
    // later statement succeeds (the spike's Q08).
    if matches!(kind, ShellKind::Pwsh | ShellKind::Powershell) {
        for failed in [
            r"Get-Item C:\no-such-low-path",
            r"Get-Item C:\no-such-low-path; Write-Output after",
        ] {
            let r = run(&spec, &dir, failed).await;
            assert_eq!(r.code, Some(1), "{name}: {failed}: {}", r.err);
        }
    }

    // A multi-line script runs every line.
    let lines = format!(
        "{}\n{}\n{}",
        (s.echo)("one"),
        (s.echo)("two"),
        (s.echo)("three")
    );
    let r = run(&spec, &dir, &lines).await;
    assert_eq!(r.out, "one\ntwo\nthree\n", "{name}: {}", r.err);

    // Quotes and backslashes reach the shell as written.
    let r = run(&spec, &dir, s.quotes).await;
    assert_eq!(r.out.trim_end(), r#"a "b" 'c' C:\x\y"#, "{name}: {}", r.err);

    if let Some(and) = s.and {
        let r = run(&spec, &dir, and).await;
        assert_eq!(r.out, "a\nyes\n", "{name}: {}", r.err);
    }

    // A 40,000-character script, past the command line's limit.
    let line = (s.echo)("0123456789012345678901234567890123456789");
    let count = 40_000 / (line.len() + 1) + 1;
    let long = format!("{}\n{}", vec![line; count].join("\n"), (s.echo)("end"));
    assert!(long.chars().count() >= 40_000);
    let r = run(&spec, &dir, &long).await;
    assert_eq!(r.code, Some(0), "{name}: {}", r.err);
    assert_eq!(r.out.lines().count(), count + 1, "{name}: {}", r.err);
    assert_eq!(r.out.lines().last(), Some("end"), "{name}");
    // The script file is gone once read (cmd's stays a day).
    if kind != ShellKind::Cmd {
        let left = std::fs::read_dir(dir.join("cache").join("scripts"))
            .map(|d| d.count())
            .unwrap_or(0);
        assert_eq!(left, 0, "{name}: a script file was left");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn git_bash_runs_every_case() {
    every_case(ShellKind::GitBash).await;
}

#[tokio::test]
async fn pwsh_runs_every_case() {
    every_case(ShellKind::Pwsh).await;
}

#[tokio::test]
async fn powershell_runs_every_case() {
    every_case(ShellKind::Powershell).await;
}

#[tokio::test]
async fn cmd_runs_every_case() {
    every_case(ShellKind::Cmd).await;
}

fn size(beat: &Path) -> u64 {
    std::fs::metadata(beat).map(|m| m.len()).unwrap_or(0)
}

/// The shell starts this test binary as a grandchild that beats; a kill of the tree stops
/// the beat.
async fn a_kill_stops_the_grandchild(kind: ShellKind) {
    let dir = tempdir("kill");
    let Some(spec) = shell(kind, &dir.join("cache")) else {
        return;
    };
    let beat = dir.join("beat");
    let exe = std::env::current_exe().unwrap().display().to_string();
    let command = match kind {
        // A second command keeps bash as the parent.
        ShellKind::GitBash => format!(
            "'{}' beat_helper --exact; echo done",
            exe.replace('\\', "/")
        ),
        ShellKind::Pwsh | ShellKind::Powershell => format!("& '{exe}' beat_helper --exact"),
        _ => format!("\"{exe}\" beat_helper --exact"),
    };
    let mut c = spec.command_line(&command).command(&dir);
    c.env(BEAT, &beat)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let (mut child, mut tree) = low_core::proc::spawn(&mut c).unwrap();
    assert!(tree.contained(), "{}: not in a job", spec.name());
    let start = Instant::now();
    while size(&beat) == 0 {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "{}: the grandchild never beat",
            spec.name()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tree.kill();
    let _ = child.kill().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let a = size(&beat);
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(
        size(&beat),
        a,
        "{}: a grandchild outlived the kill",
        spec.name()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn git_bash_kill_stops_the_grandchild() {
    a_kill_stops_the_grandchild(ShellKind::GitBash).await;
}

#[tokio::test]
async fn pwsh_kill_stops_the_grandchild() {
    a_kill_stops_the_grandchild(ShellKind::Pwsh).await;
}

#[tokio::test]
async fn powershell_kill_stops_the_grandchild() {
    a_kill_stops_the_grandchild(ShellKind::Powershell).await;
}

#[tokio::test]
async fn cmd_kill_stops_the_grandchild() {
    a_kill_stops_the_grandchild(ShellKind::Cmd).await;
}
