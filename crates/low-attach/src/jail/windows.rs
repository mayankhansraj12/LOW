//! Windows: the reader child runs in an AppContainer with no capabilities, named
//! `low.reader`, in a Job object (`low_jail::windows::appcontainer`): no network (loopback
//! included), no user profile, read on the job's one file and modify on its folder only for
//! the job's length, no other program (the child-process policy and a one-process job),
//! and it ends with LOW.
//!
//! std cannot start such a child, so this side does not make a `Command` ([`command`] is
//! `None`): [`talk`] starts it with `low_jail`'s own spawner and talks over its three pipes
//! as the worker does over a `Command`'s. The pipes are anonymous and blocking (an
//! AppContainer cannot open the named pipes std and tokio use), so each read runs on
//! tokio's blocking threads.
//!
//! **Falling back.** Once it has read its job, the child checks that it is in the
//! container and says so on stdout ([`enter`], [`ENTERED`]) before it opens the file. A
//! child that ends without an answer and without having said it never reached the reader:
//! the jail stopped it (it did not start, or a DLL failed to initialise), so the job runs
//! again without the jail and [`super::describe`] says why. One that said it and then died
//! crashed in the reader, and is answered as a crash: a hostile file cannot buy itself an
//! unjailed second run.

use crate::worker::{self, Done, Failed, Line, Refused};
use low_jail::windows::appcontainer::{self, Container};
use low_types::StageProgress;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// `LOW_ATTACH_JAIL`'s value in the jailed child.
const PART: &str = "appcontainer";

/// What the jailed child says once it is in, before it reads the file.
const ENTERED: &str = r#"{"jail":"appcontainer"}"#;

/// After the child ends, how long its pipes may take to close: a program another thread
/// started at the same moment may hold a copy of their ends.
const GRACE: Duration = Duration::from_secs(2);

/// A line longer than this is dropped (the answer and progress lines are short).
const MAX_LINE: usize = 16 << 20;

/// The readers' container.
#[derive(Clone, Debug)]
pub(super) struct Plan {
    container: Container,
}

pub(super) fn check() -> Result<Plan, String> {
    Container::open(appcontainer::READER)
        .map(|container| Plan { container })
        .map_err(|e| format!("the readers' AppContainer cannot be made here ({e})"))
}

pub(super) fn describe(_: &Plan) -> String {
    "appcontainer + job".into()
}

/// None: Windows' jailed child is not a `Command` ([`talk`]).
pub(super) fn command(
    _: &Plan,
    _: &Path,
    _: &[String],
    _: &Path,
    _: &Path,
) -> Option<super::Jailed> {
    None
}

/// The AppContainer has no wrapper of its own that speaks; [`talk`] judges its failures
/// by whether the child said [`ENTERED`].
pub(super) fn wrapper_failed(_: Option<i32>, _: &str) -> bool {
    false
}

/// In the child: check that it is in the container, then say so ([`ENTERED`]).
pub(super) fn enter(parts: &str, _: &Path, _: &Path) -> Result<(), String> {
    if parts.split(',').any(|p| p.trim() == PART) {
        match appcontainer::inside() {
            Ok(true) => {}
            Ok(false) => return Err("this reader child is not in its AppContainer".into()),
            Err(e) => return Err(format!("cannot tell whether this child is jailed ({e})")),
        }
    }
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "\n{ENTERED}");
    let _ = out.flush();
    Ok(())
}

/// What the child said.
#[derive(Default)]
struct Heard {
    entered: bool,
    answer: Option<Result<Done, Refused>>,
    /// The first line of stderr.
    err: String,
}

/// Run `exe args` in the container on one job (`line`), allowed to read `src` and to work
/// in `out`; `on` hears its progress. `Err`: the jail stopped it before the reader ran,
/// with what it said, and the job is to run again without it.
#[allow(clippy::too_many_arguments)]
pub(super) async fn talk(
    plan: &Plan,
    exe: &Path,
    args: &[String],
    src: &Path,
    out: &Path,
    line: &str,
    limit: Duration,
    on: &(dyn Fn(StageProgress) + Send + Sync),
) -> Result<Result<Done, Refused>, String> {
    let mut env: Vec<(OsString, OsString)> = vec![
        (worker::ENV.into(), "1".into()),
        (super::LOCK_ENV.into(), PART.into()),
    ];
    // What the OS needs to start a process (names are one variable whatever their case).
    // Starting one in an AppContainer also builds the container's own folders from the
    // profile's paths, and fails ("could not find the environment option", 203) without
    // them; they are paths only, and the container cannot use them to reach the profile.
    for keep in [
        "SystemRoot",
        "windir",
        "SystemDrive",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramData",
        "ALLUSERSPROFILE",
        "TEMP",
        "TMP",
    ] {
        if let Some(v) = std::env::var_os(keep) {
            env.push((keep.into(), v));
        }
    }
    let container = plan.container.clone();
    let (exe, args, src, out) = (
        exe.to_path_buf(),
        args.to_vec(),
        src.to_path_buf(),
        out.to_path_buf(),
    );
    // The grants and `CreateProcessW` block briefly; off the async threads.
    let spawned = blocking(move || {
        appcontainer::spawn(
            &container,
            &appcontainer::Request {
                exe: &exe,
                args: &args,
                env: &env,
                read: &src,
                work: &out,
            },
        )
    })
    .await;
    let mut jailed = match spawned {
        Some(Ok(j)) => j,
        Some(Err(e)) => return Err(format!("the AppContainer did not start: {e}")),
        None => return Err("the AppContainer did not start".into()),
    };
    let Some(pipes) = jailed.take_pipes() else {
        return Err("the AppContainer's child has no pipes".into());
    };
    let process = jailed.process().clone();

    let heard = Mutex::new(Heard::default());
    let hear = || heard.lock().unwrap_or_else(|e| e.into_inner());
    let job = format!("{line}\n");
    let mut stdin = pipes.stdin;
    // A child that dies first closes the pipe; its answer (none) tells.
    let write = blocking(move || {
        let _ = stdin.write_all(job.as_bytes());
    });
    let read_out = pump(pipes.stdout, |l| {
        if l == ENTERED {
            hear().entered = true;
            return;
        }
        match worker::parse_line(l) {
            Some(Line::Progress(p)) => on(p),
            Some(Line::Answer(a)) => hear().answer = Some(a),
            None => {}
        }
    });
    let read_err = pump(pipes.stderr, |l| {
        let mut h = hear();
        if h.err.is_empty() {
            h.err = l.chars().take(200).collect();
        }
    });
    let waited = {
        let process = process.clone();
        blocking(move || process.wait(None).ok().flatten())
    };
    let all = async {
        let mut reading = std::pin::pin!(async { tokio::join!(write, read_out, read_err) });
        let mut waited = std::pin::pin!(waited);
        tokio::select! {
            _ = &mut reading => {
                match tokio::time::timeout(GRACE, &mut waited).await {
                    Ok(code) => code.flatten(),
                    Err(_) => {
                        jailed.terminate();
                        None
                    }
                }
            }
            code = &mut waited => {
                // Ended: what is in the pipes is read; a stray copy of their ends must not
                // keep us waiting for their close.
                let _ = tokio::time::timeout(GRACE, &mut reading).await;
                code.flatten()
            }
        }
    };
    let ended = tokio::time::timeout(limit, all).await;
    // The child is ended (or ending) before the grants are taken back.
    jailed.terminate();
    let _ = blocking(move || {
        let _ = process.wait(Some(GRACE));
        drop(jailed);
    })
    .await;
    let Ok(code) = ended else {
        return Ok(Err(Failed::TimedOut.into()));
    };
    let heard = heard.into_inner().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = heard.answer {
        return Ok(a);
    }
    if heard.entered {
        // It reached the reader and died there: a crash, never a second run unjailed (a
        // `low-jail:` line after this point is the file's doing, not the jail's).
        return Ok(Err(Failed::Crashed.into()));
    }
    // It never reached the reader: the jail stopped it (its own lock's `low-jail: …` among
    // the ways).
    Err(if !heard.err.is_empty() {
        heard.err
    } else {
        match code {
            Some(c) => format!("its child ended with {c:#010x} before it read its job"),
            None => "its child ended before it read its job".into(),
        }
    })
}

/// `f` on tokio's blocking threads; `None` if it panicked.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

/// Read `file` to its end, a line at a time into `each` (without its line end).
async fn pump(file: std::fs::File, mut each: impl FnMut(&str)) {
    let mut file = Some(file);
    let mut pending: Vec<u8> = Vec::new();
    while let Some(f) = file.take() {
        let read = blocking(move || {
            let mut f = f;
            let mut chunk = vec![0u8; 8192];
            let n = f.read(&mut chunk).unwrap_or(0);
            chunk.truncate(n);
            (f, chunk)
        })
        .await;
        let Some((f, chunk)) = read else { break };
        if chunk.is_empty() {
            break;
        }
        file = Some(f);
        pending.extend_from_slice(&chunk);
        while let Some(i) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=i).collect();
            each(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']));
        }
        if pending.len() > MAX_LINE {
            pending.clear();
        }
    }
    if !pending.is_empty() {
        each(String::from_utf8_lossy(&pending).trim_end_matches(['\r', '\n']));
    }
}
