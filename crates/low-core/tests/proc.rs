//! Process trees: stopping a command (a timeout, an interrupt, the session closing) stops
//! what it started too, on every OS; on Windows the command is in a Job object, skips the
//! registry's AutoRun and does not share our console. Output split between reads keeps
//! its characters.
//!
//! The grandchild is this test binary itself, run as `<binary> beat_helper --exact`: it
//! appends to a file every 100 ms, so a file that stops growing means it is gone.

use low_core::proc::{self, Tree, Utf8Stream};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// The file the helper beats into; the helper does nothing when it is not set.
const BEAT: &str = "LOW_PROC_TEST_BEAT";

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
        "low-proc-{name}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `command` in the shell, as `bash` and the hooks run it.
fn shell(command: &str, dir: &Path) -> tokio::process::Command {
    let mut c = if cfg!(windows) {
        let mut c = tokio::process::Command::new("cmd");
        c.args(proc::CMD_FLAGS);
        c
    } else {
        let mut c = tokio::process::Command::new("/bin/sh");
        c.arg("-c");
        c
    };
    proc::shell_arg(&mut c, command);
    proc::prepare(&mut c);
    c.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    c
}

/// A shell whose child (our grandchild) beats into `beat`.
fn beating(dir: &Path, beat: &Path) -> tokio::process::Command {
    let exe = std::env::current_exe().unwrap();
    let exe = exe.display();
    // The shell stays as the parent: `&` and `wait` (sh), `&` and a second command (cmd).
    let command = if cfg!(windows) {
        format!("\"{exe}\" beat_helper --exact & echo done")
    } else {
        format!("'{exe}' beat_helper --exact & wait")
    };
    let mut c = shell(&command, dir);
    c.env(BEAT, beat)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

fn size(beat: &Path) -> u64 {
    std::fs::metadata(beat).map(|m| m.len()).unwrap_or(0)
}

async fn wait_for_beat(beat: &Path) {
    let start = Instant::now();
    while size(beat) == 0 {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "the grandchild never beat"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn assert_stopped(beat: &Path) {
    tokio::time::sleep(Duration::from_millis(400)).await;
    let a = size(beat);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(size(beat), a, "a grandchild outlived the kill");
}

#[tokio::test]
async fn a_kill_stops_the_grandchild() {
    let d = tempdir("kill");
    let beat = d.join("beat");
    let mut child = beating(&d, &beat).spawn().unwrap();
    let mut tree = Tree::new(&child);
    assert!(tree.contained());
    wait_for_beat(&beat).await;
    tree.kill();
    let _ = child.kill().await;
    assert_stopped(&beat).await;
    let _ = std::fs::remove_dir_all(&d);
}

/// The call dropped (the session closed): the tree goes with it.
#[tokio::test]
async fn dropping_the_tree_stops_the_grandchild() {
    let d = tempdir("drop");
    let beat = d.join("beat");
    let child = beating(&d, &beat).spawn().unwrap();
    let tree = Tree::new(&child);
    wait_for_beat(&beat).await;
    drop(tree);
    drop(child);
    assert_stopped(&beat).await;
    let _ = std::fs::remove_dir_all(&d);
}

#[tokio::test]
async fn a_command_that_ends_gives_its_exit_code_and_output() {
    let d = tempdir("exit");
    for (command, code) in [("exit 0", 0), ("exit 3", 3)] {
        let child = shell(command, &d).spawn().unwrap();
        let tree = Tree::new(&child);
        let out = child.wait_with_output().await.unwrap();
        tree.release();
        assert_eq!(out.status.code(), Some(code), "{command}");
    }
    // The command reaches the shell as written, quotes included.
    let child = shell("echo \"a  b\"", &d).spawn().unwrap();
    let tree = Tree::new(&child);
    let out = child.wait_with_output().await.unwrap();
    tree.release();
    let text = String::from_utf8_lossy(&out.stdout);
    let want = if cfg!(windows) { "\"a  b\"" } else { "a  b" };
    assert_eq!(text.trim_end(), want);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_character_split_between_reads_survives() {
    let text = "naïve → 世界 🎉 done";
    let bytes = text.as_bytes();
    // Every cut, and one byte at a time.
    for cut in 0..=bytes.len() {
        let mut d = Utf8Stream::default();
        let got = d.push(&bytes[..cut]) + &d.push(&bytes[cut..]) + &d.finish();
        assert_eq!(got, text, "cut at {cut}");
    }
    let mut d = Utf8Stream::default();
    let mut got: String = bytes.iter().map(|b| d.push(&[*b])).collect();
    got.push_str(&d.finish());
    assert_eq!(got, text);
    // A cut character at the very end, and bytes that are not UTF-8, read as before.
    let mut d = Utf8Stream::default();
    assert_eq!(d.push(b"ok \xe4\xb8"), "ok ");
    assert_eq!(d.finish(), "\u{fffd}");
    let mut d = Utf8Stream::default();
    assert_eq!(d.push(b"a\xffb"), "a\u{fffd}b");
}

/// Not a test: LOW with a command running. It holds a beating tree until it is killed.
#[cfg(windows)]
#[tokio::test]
async fn holder_helper() {
    let Some(beat) = std::env::var_os(HOLD) else {
        return;
    };
    let beat = PathBuf::from(beat);
    let dir = beat.parent().unwrap().to_path_buf();
    let child = beating(&dir, &beat).spawn().unwrap();
    let _tree = Tree::new(&child);
    tokio::time::sleep(Duration::from_secs(60)).await;
}

#[cfg(windows)]
const HOLD: &str = "LOW_PROC_TEST_HOLD";

/// The job is `KILL_ON_JOB_CLOSE`: when LOW ends without stopping anything (killed, as
/// with a crash), Windows ends the tree.
#[cfg(windows)]
#[tokio::test]
async fn lows_end_ends_the_tree() {
    let d = tempdir("hold");
    let beat = d.join("beat");
    let mut low = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["holder_helper", "--exact"])
        .env(HOLD, &beat)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    wait_for_beat(&beat).await;
    // TerminateProcess: no destructor runs, only the handles close.
    let _ = low.kill().await;
    assert_stopped(&beat).await;
    let _ = std::fs::remove_dir_all(&d);
}

/// `cmd /D`: the AutoRun command in the registry does not run before ours. The value is
/// set for the test only when it is not set already, and removed after.
#[cfg(windows)]
#[tokio::test]
async fn cmd_skips_the_registrys_autorun() {
    const KEY: &str = r"HKCU\Software\Microsoft\Command Processor";
    let reg = |args: &[&str]| {
        std::process::Command::new("reg")
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    if reg(&["query", KEY, "/v", "AutoRun"]) {
        eprintln!("an AutoRun command is set already: not touching it");
        return;
    }
    struct Unset<F: Fn(&[&str]) -> bool>(F);
    impl<F: Fn(&[&str]) -> bool> Drop for Unset<F> {
        fn drop(&mut self) {
            (self.0)(&["delete", KEY, "/v", "AutoRun", "/f"]);
        }
    }
    assert!(reg(&[
        "add",
        KEY,
        "/v",
        "AutoRun",
        "/t",
        "REG_SZ",
        "/d",
        "set LOW_AUTORUN_RAN=1",
        "/f"
    ]));
    let _unset = Unset(reg);
    let d = tempdir("autorun");
    let probe = "echo [%LOW_AUTORUN_RAN%]";
    // Without /D it runs: the check can see it.
    let plain = tokio::process::Command::new("cmd")
        .args(["/C", "echo", "[%LOW_AUTORUN_RAN%]"])
        .env_remove("LOW_AUTORUN_RAN")
        .output()
        .await
        .unwrap();
    if !String::from_utf8_lossy(&plain.stdout).contains("[1]") {
        eprintln!("AutoRun did not run even without /D here: nothing to compare");
        return;
    }
    let mut c = shell(probe, &d);
    c.env_remove("LOW_AUTORUN_RAN");
    let out = c.output().await.unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("[%LOW_AUTORUN_RAN%]"), "{text}");
    let _ = std::fs::remove_dir_all(&d);
}

/// `CREATE_NO_WINDOW`: a command is not attached to our console (when this test has one).
#[cfg(windows)]
#[tokio::test]
async fn commands_do_not_share_our_console() {
    use windows_sys::Win32::System::Console::GetConsoleProcessList;
    fn attached() -> Vec<u32> {
        let mut ids = vec![0u32; 1024];
        // SAFETY: the buffer and its length.
        let n = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) } as usize;
        ids.truncate(n.min(1024));
        ids
    }
    if attached().is_empty() {
        eprintln!("this test has no console: nothing to compare");
        return;
    }
    let d = tempdir("console");
    // A child started plainly shares it: the check can see that.
    let mut plain = tokio::process::Command::new("cmd")
        .args(["/D", "/C", "ping", "-n", "6", "127.0.0.1"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let shared = plain.id().is_some_and(|id| attached().contains(&id));
    let _ = plain.kill().await;
    if !shared {
        eprintln!("a plain child is not on our console list either: nothing to compare");
        return;
    }
    let mut child = shell("ping -n 6 127.0.0.1", &d).spawn().unwrap();
    let mut tree = Tree::new(&child);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let id = child.id().unwrap();
    assert!(!attached().contains(&id), "the command shares our console");
    tree.kill();
    let _ = child.kill().await;
    let _ = std::fs::remove_dir_all(&d);
}
