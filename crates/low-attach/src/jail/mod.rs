//! The OS sandbox around a reader child (plan 9.2, plan-windows-shell 2.2, docs/sandbox.md
//! "The reader child").
//!
//! The process boundary is the main defence: the readers are memory-safe Rust, and a
//! reader that panics, loops or allocates is killed without taking the host along. The
//! sandbox is the second one, for a reader that a hostile file could make do more. On
//! every OS it holds the same four things: the child cannot read beside its job (nor your
//! home), write outside its job's folder, reach the network, or start a program.
//!
//! - **macOS** (`macos.rs`): `sandbox-exec` with a profile of its own, stricter than the
//!   one `bash` gets.
//! - **Linux** (`linux.rs`): bubblewrap when it works (no network, no home, a read-only
//!   root holding only the system's libraries, LOW's program and the job's two paths),
//!   and in every case the child locks itself after reading its job: a strict Landlock
//!   ruleset and a seccomp filter (`low_jail::landlock::reader`). Without bubblewrap the
//!   lock stands alone.
//! - **Windows** (`windows.rs`): an AppContainer with no capabilities (`low.reader`) in a
//!   one-process Job object, granted read on the job's file and modify on its folder for
//!   the job's length. std cannot start such a child, so it is started and talked to by
//!   [`talk`], not as a [`Jailed`] command.
//!
//! The sandbox is checked once a process. When it cannot work here the children run
//! without it, and [`describe`] says why; when it fails to start for a job, that job runs
//! again without it, later jobs skip it, and [`describe`] says so too.
//! `LOW_SANDBOX_MECHANISM=none` turns it off, as it does for `bash`.

use std::path::Path;
use std::sync::Mutex;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
use macos as imp;
#[cfg(windows)]
use windows as imp;

/// Any other system: the process boundary only.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod imp {
    use std::path::Path;

    #[derive(Clone, Debug)]
    pub(super) enum Plan {}

    pub(super) fn check() -> Result<Plan, String> {
        Err("LOW has no sandbox for readers on this system".into())
    }

    pub(super) fn describe(plan: &Plan) -> String {
        match *plan {}
    }

    pub(super) fn command(
        plan: &Plan,
        _: &Path,
        _: &[String],
        _: &Path,
        _: &Path,
    ) -> Option<super::Jailed> {
        match *plan {}
    }

    pub(super) fn wrapper_failed(_: Option<i32>, _: &str) -> bool {
        false
    }

    pub(super) fn enter(_: &str, _: &Path, _: &Path) -> Result<(), String> {
        Ok(())
    }
}

/// Set in a jailed child's environment: what it must put on itself once it has read its
/// job (`landlock,seccomp` on Linux). A child that cannot exits at once with
/// [`LOCK_FAILED`] on stderr and code [`LOCK_EXIT`].
pub(crate) const LOCK_ENV: &str = "LOW_ATTACH_JAIL";

/// How a child that could not lock itself starts its stderr.
pub(crate) const LOCK_FAILED: &str = "low-jail:";

/// Its exit code (`EX_OSERR`).
pub(crate) const LOCK_EXIT: i32 = 71;

/// A reader child's command inside the sandbox, and what to add to its (cleared)
/// environment.
// Windows makes none: its jailed child is started by [`talk`].
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) struct Jailed {
    pub cmd: tokio::process::Command,
    pub env: Vec<(&'static str, String)>,
}

#[derive(Clone, Debug)]
enum State {
    Unchecked,
    On(imp::Plan),
    Off(String),
}

static STATE: Mutex<State> = Mutex::new(State::Unchecked);

fn turned_off() -> bool {
    std::env::var("LOW_SANDBOX_MECHANISM").is_ok_and(|m| m == "none")
}

/// The state, checked once a process.
fn state() -> State {
    if turned_off() {
        return State::Off("turned off (LOW_SANDBOX_MECHANISM=none)".into());
    }
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(*s, State::Unchecked) {
        *s = match imp::check() {
            Ok(plan) => State::On(plan),
            Err(why) => State::Off(why),
        };
    }
    s.clone()
}

/// Whether reader children run inside the OS sandbox on this computer.
pub fn available() -> bool {
    matches!(state(), State::On(_))
}

/// How the readers are held, for `low doctor` and Settings › Permissions › Sandbox:
/// `seatbelt`, `bubblewrap + landlock ABI 5 + seccomp`, `landlock ABI 5 + seccomp`,
/// `appcontainer + job`, or
/// `no sandbox (the process boundary only): <why>`. Checks once a process, as
/// [`available`] does: at most one short process.
pub fn describe() -> String {
    words(&state())
}

/// [`describe`] when the sandbox has been checked in this process; `None` before. Runs
/// nothing.
pub fn checked() -> Option<String> {
    if turned_off() {
        return Some(words(&state()));
    }
    let s = STATE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    (!matches!(s, State::Unchecked)).then(|| words(&s))
}

fn words(s: &State) -> String {
    match s {
        State::On(plan) => imp::describe(plan),
        State::Off(why) => format!("no sandbox (the process boundary only): {why}"),
        State::Unchecked => "not checked yet".into(),
    }
}

/// The command that runs `exe args` inside the sandbox, allowed to read `src` and to read
/// and write `out`, with `out` as its working directory. `None`: no sandbox here.
pub(crate) fn command(exe: &Path, args: &[String], src: &Path, out: &Path) -> Option<Jailed> {
    match state() {
        State::On(plan) => imp::command(&plan, exe, args, src, out),
        _ => None,
    }
}

/// Windows: run `exe args` on one job (`line`) in the AppContainer, allowed to read `src`
/// and to work in `out`. `None`: no sandbox here (run it as any child). `Some(Err(said))`:
/// the jail stopped the child before the reader ran; give up on it ([`give_up`]) and run
/// the job again without it.
#[cfg(windows)]
pub(crate) async fn talk(
    exe: &Path,
    args: &[String],
    src: &Path,
    out: &Path,
    line: &str,
    limit: std::time::Duration,
    on: &(dyn Fn(low_types::StageProgress) + Send + Sync),
) -> Option<Result<Result<crate::worker::Done, crate::worker::Refused>, String>> {
    match state() {
        State::On(plan) => Some(imp::talk(&plan, exe, args, src, out, line, limit, on).await),
        _ => None,
    }
}

/// Whether a child that ended without an answer was stopped by the sandbox itself, before
/// the reader ran: its wrapper (`sandbox-exec: …`, `bwrap: …`), or its own lock
/// ([`LOCK_FAILED`]). Its job is run again without the sandbox, and later jobs skip it.
pub(crate) fn wrapper_failed(code: Option<i32>, stderr: &str) -> bool {
    (code == Some(LOCK_EXIT) && stderr.starts_with(LOCK_FAILED))
        || imp::wrapper_failed(code, stderr)
}

/// Children run without the sandbox from now on, in this process; `stderr` is what the
/// wrapper said, for [`describe`].
pub(crate) fn give_up(stderr: &str) {
    let said = stderr.trim();
    let why = if said.is_empty() {
        "it failed to start for a job, so readers run without it".to_string()
    } else {
        format!("it failed to start for a job ({said}), so readers run without it")
    };
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = State::Off(why);
}

/// In the child, once it has read its job: put on itself what [`LOCK_ENV`] says. `Err`:
/// it could not, and must not do the job.
pub(crate) fn enter(src: &Path, out: &Path) -> Result<(), String> {
    match std::env::var(LOCK_ENV) {
        Ok(parts) if !parts.is_empty() => imp::enter(&parts, src, out),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_that_fails_is_the_wrappers_failure_and_is_said() {
        assert!(wrapper_failed(
            Some(71),
            "low-jail: this kernel has no Landlock"
        ));
        assert!(!wrapper_failed(Some(71), "thread 'main' panicked"));
        assert!(!wrapper_failed(Some(0), "low-jail: x"));
        let off = words(&State::Off(
            "no bubblewrap, no Landlock in this kernel".into(),
        ));
        assert_eq!(
            off,
            "no sandbox (the process boundary only): no bubblewrap, no Landlock in this kernel"
        );
    }
}
