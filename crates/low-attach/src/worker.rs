//! The reader child (plan 9.1, 9.2): every reader that parses a file runs in a
//! short-lived copy of `low` (or `low-app`) started for one job.
//!
//! - [`child`] is the first call in both `main`s, beside `sandbox::probe_child()`. When
//!   [`ENV`] is set, the process reads one [`Job`] (a JSON line) from stdin, does it,
//!   writes progress lines and one answer line to stdout, and exits.
//! - [`run`] starts that child from `current_exe()` with a minimal environment, the job's
//!   folder as its working directory and a time limit, and reads its answer. A crash, a
//!   kill and a bad answer are all [`Failed`]; the parent goes on.
//!
//! The wire, one JSON object a line:
//!
//! ```text
//! parent -> child  {"job":"pdf","src":"/…/tmp/x/src","out":"/…/tmp/x/out","max_pages":2000,"thumb":true}
//! child -> parent  {"progress":{"phase":"reading","done":37,"total":120}}
//! child -> parent  {"ok":true,"pages":120,"text_layer":true,"text_bytes":318800,"files":{"text":"text.txt","thumb":"thumb.jpg"}}
//! child -> parent  {"ok":false,"why":"encrypted"}
//! child -> parent  {"ok":false,"why":"too_large","pages":3000}
//! ```
//!
//! A refusal carries what the reader learnt before it gave up ([`Refused`]), so the words
//! can name it ([`Refused::unreadable`]). The child's lines are each on a line of their
//! own; anything else on its stdout is ignored.

use low_types::{FileFacts, FileKind, StageProgress, Unreadable};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Set in the child's environment: the process is a reader child.
pub const ENV: &str = "LOW_ATTACH_WORKER";

/// At most this many reader children run at once; more wait.
pub const MAX_CHILDREN: usize = 2;

/// One image form a job makes (`FormKey::Image`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageForm {
    /// The long edge, in pixels.
    pub edge: u32,
    /// Step the image down (quality, then edge) until it is at most this many bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<u64>,
}

/// One reader job. `src` is the store's staged copy; `out` is an empty folder the child
/// writes its files in, named in [`Done::files`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "job", rename_all = "snake_case")]
pub enum Job {
    /// Header limits, decode, upright, metadata off (the stored copy, `stored`), a 512 px
    /// thumbnail (`thumb`) when asked, and each of `forms` (`img-<edge>`). `stored` is
    /// written only when it differs from `src` (turned upright, or metadata dropped);
    /// `Done::media_type` is set when its format changed. Forms are PNG or JPEG.
    Image {
        src: PathBuf,
        out: PathBuf,
        #[serde(default)]
        strip_metadata: bool,
        #[serde(default)]
        thumb: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        forms: Vec<ImageForm>,
        max_pixels: u64,
        max_side: u32,
    },
    /// Page count, encryption, text by page with its index (`text`), the text-layer test;
    /// with the renderer, page 1 at 512 px (`thumb`) when asked.
    Pdf {
        src: PathBuf,
        out: PathBuf,
        max_pages: u32,
        #[serde(default)]
        thumb: bool,
    },
    /// Pages `pages` drawn within `edge` px (`page-<n>-<edge>`). Needs the renderer.
    PdfPages {
        src: PathBuf,
        out: PathBuf,
        pages: [u32; 2],
        edge: u32,
    },
    /// A spreadsheet, a Word document or slides as text (`text`).
    Office {
        src: PathBuf,
        out: PathBuf,
        kind: FileKind,
        /// At most this many rows a sheet, and columns (1,000 and 64).
        max_rows: u32,
        max_cols: u32,
    },
}

impl Job {
    /// The job's time limit (plan 9.2): 10 s for an image, 60 s for a PDF's text, 5 s plus
    /// 2 s a page for page images, 30 s for an Office file.
    pub fn limit(&self) -> Duration {
        match self {
            Job::Image { .. } => Duration::from_secs(10),
            Job::Pdf { .. } => Duration::from_secs(60),
            Job::PdfPages { pages, .. } => {
                let n = u64::from(pages[1].saturating_sub(pages[0]) + 1);
                Duration::from_secs(5 + 2 * n)
            }
            Job::Office { .. } => Duration::from_secs(30),
        }
    }
}

/// A job done: what the reader learnt, and the files it wrote in `out`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    /// The stored copy's media type, when the reader re-encoded it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(flatten)]
    pub facts: FileFacts,
    /// By form stem (`stored`, `thumb`, `text`, `text_index`, `img-1568`, `page-3-1568`):
    /// the file's name in `out`.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
}

/// Why a job failed. The child answers the first four; the parent adds the last two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failed {
    Encrypted,
    Damaged,
    TooLarge,
    /// The job is not one this build does (pages without the renderer).
    Unsupported,
    /// Past its time limit: killed.
    TimedOut,
    /// It exited without an answer, or with one that did not parse.
    Crashed,
}

/// A failed job, with what the reader learnt before it gave up: a PDF's page count, an
/// image's size, so the refusal can name them ("poster.png is 12000 × 9000").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    pub why: Failed,
    #[serde(flatten)]
    pub facts: FileFacts,
}

impl From<Failed> for Refused {
    fn from(why: Failed) -> Refused {
        Refused {
            why,
            facts: FileFacts::default(),
        }
    }
}

impl Refused {
    /// Why the file is not added, for the words of `low_view::attach::refused`. A crash
    /// is "damaged": a reader that dies on a file could not read it.
    pub fn unreadable(&self) -> Unreadable {
        let f = &self.facts;
        match self.why {
            Failed::Encrypted => Unreadable::Encrypted,
            Failed::TimedOut => Unreadable::TimedOut,
            Failed::TooLarge => match (f.width, f.height, f.pages) {
                (Some(width), Some(height), _) => Unreadable::TooManyPixels { width, height },
                (_, _, Some(pages)) => Unreadable::TooManyPages { pages },
                _ => Unreadable::Damaged,
            },
            Failed::Unsupported => Unreadable::Unknown,
            Failed::Damaged | Failed::Crashed => Unreadable::Damaged,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Progress {
    progress: StageProgress,
}

#[derive(Serialize, Deserialize)]
struct Refusal {
    ok: bool,
    #[serde(flatten)]
    refused: Refused,
}

/// The answer line for `result`.
pub fn answer_line(result: &Result<Done, Failed>) -> String {
    full_answer_line(&result.clone().map_err(Refused::from))
}

/// The answer line for `result`, with a refusal's facts.
pub fn full_answer_line(result: &Result<Done, Refused>) -> String {
    match result {
        Ok(done) => {
            // `{"ok":true,` then the fields in their declared order.
            let body = serde_json::to_string(done).unwrap_or_else(|_| "{}".into());
            match body.strip_prefix('{') {
                Some("}") | None => r#"{"ok":true}"#.into(),
                Some(rest) => format!(r#"{{"ok":true,{rest}"#),
            }
        }
        Err(refused) => serde_json::to_string(&Refusal {
            ok: false,
            refused: refused.clone(),
        })
        .unwrap_or_default(),
    }
}

/// A line the child wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Progress(StageProgress),
    Answer(Result<Done, Refused>),
}

/// A line the child wrote: progress, or its answer. `None`: neither.
pub fn parse_line(line: &str) -> Option<Line> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    if let Some(p) = v.get("progress") {
        return serde_json::from_value(p.clone()).ok().map(Line::Progress);
    }
    match v.get("ok")?.as_bool()? {
        true => serde_json::from_value::<Done>(v)
            .ok()
            .map(|d| Line::Answer(Ok(d))),
        false => serde_json::from_value::<Refusal>(v)
            .ok()
            .map(|r| Line::Answer(Err(r.refused))),
    }
}

/// The progress line for `p`.
pub fn progress_line(p: &StageProgress) -> String {
    serde_json::to_string(&Progress { progress: *p }).unwrap_or_default()
}

/// First in `main`: when this process is a reader child ([`ENV`] is set), do the one job
/// on stdin and answer; the caller returns the code at once. `None`: not a child.
pub fn child() -> Option<ExitCode> {
    child_with(|job| perform(job, &|p| say(&progress_line(&p))))
}

/// [`child`], doing the job with `work` once the child has read it and put the sandbox's
/// own lock on itself ([`crate::jail`]). Tests' children use it to try to get out first.
/// A child that cannot lock itself exits at once, without doing the job: the parent runs
/// it again without the sandbox.
#[doc(hidden)]
pub fn child_with(work: impl FnOnce(Job) -> Result<Done, Refused>) -> Option<ExitCode> {
    std::env::var_os(ENV)?;
    // A reader that panics is answered as damaged (or, where panics abort, the parent
    // sees the crash); its message has nowhere useful to go.
    std::panic::set_hook(Box::new(|_| {}));
    let mut line = String::new();
    let result = match std::io::stdin().read_line(&mut line) {
        Ok(_) => match serde_json::from_str::<Job>(line.trim()) {
            Ok(job) => {
                if let Err(why) = crate::jail::enter(job_src(&job), job_folder(&job)) {
                    eprintln!("{} {why}", crate::jail::LOCK_FAILED);
                    std::process::exit(crate::jail::LOCK_EXIT);
                }
                work(job)
            }
            Err(_) => Err(Failed::Unsupported.into()),
        },
        Err(_) => Err(Failed::Crashed.into()),
    };
    say(&full_answer_line(&result));
    Some(ExitCode::SUCCESS)
}

/// One line on stdout, on a line of its own whatever came before it.
fn say(line: &str) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "\n{line}");
    let _ = out.flush();
}

/// Does one job in this process. Only the child calls it, and tests: a reader that
/// panics is answered as damaged where panics unwind.
pub fn perform(job: Job, on: &dyn Fn(StageProgress)) -> Result<Done, Refused> {
    let work = std::panic::AssertUnwindSafe(|| match job {
        Job::Image {
            src,
            out,
            strip_metadata,
            thumb,
            forms,
            max_pixels,
            max_side,
        } => crate::img::read(&crate::img::ImageJob {
            src: &src,
            out: &out,
            strip_metadata,
            thumb,
            forms: &forms,
            max_pixels,
            max_side,
        }),
        Job::Pdf {
            src,
            out,
            max_pages,
            thumb,
        } => crate::pdf::read(&src, &out, max_pages, thumb, on),
        Job::PdfPages {
            src,
            out,
            pages,
            edge,
        } => crate::pdf::pages(&src, &out, pages, edge, on),
        Job::Office {
            src,
            out,
            kind,
            max_rows,
            max_cols,
        } => crate::office::read(&src, &out, kind, max_rows, max_cols),
    });
    std::panic::catch_unwind(work).unwrap_or_else(|_| Err(Failed::Damaged.into()))
}

/// The program a reader child is: this executable, with arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub exe: PathBuf,
    pub args: Vec<String>,
}

impl Program {
    /// This executable (`current_exe()`), without arguments: `low` and `low-app` call
    /// [`child`] first in `main`.
    pub fn current() -> Option<Program> {
        Some(Program {
            exe: std::env::current_exe().ok()?,
            args: Vec::new(),
        })
    }
}

static CHILD: std::sync::Mutex<Option<Program>> = std::sync::Mutex::new(None);

/// Tests only: start reader children as `program` instead of this executable: an
/// integration test's binary, whose `worker_child` test calls [`child`] first.
#[doc(hidden)]
pub fn set_child_program(program: Program) {
    *CHILD.lock().unwrap_or_else(|e| e.into_inner()) = Some(program);
}

/// Runs `job` in a reader child, killed after `limit`; `on` hears its progress.
pub async fn run(
    job: Job,
    limit: Duration,
    on: &(dyn Fn(StageProgress) + Send + Sync),
) -> Result<Done, Failed> {
    run_full(job, limit, on).await.map_err(|r| r.why)
}

/// [`run`], with a refusal's facts ([`Refused::unreadable`] words it).
pub async fn run_full(
    job: Job,
    limit: Duration,
    on: &(dyn Fn(StageProgress) + Send + Sync),
) -> Result<Done, Refused> {
    let set = CHILD.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match set.or_else(Program::current) {
        Some(program) => run_with(&program, job, limit, on).await,
        None => Err(Failed::Crashed.into()),
    }
}

/// [`run_full`] with `program` as the child. At most [`MAX_CHILDREN`] run at once; more
/// wait (the wait is not part of `limit`). Where the OS sandbox works the child runs in it
/// ([`crate::jail`]); a wrapper that fails to start runs the job again without it.
pub async fn run_with(
    program: &Program,
    job: Job,
    limit: Duration,
    on: &(dyn Fn(StageProgress) + Send + Sync),
) -> Result<Done, Refused> {
    let _slot = slots::acquire().await;
    let line = serde_json::to_string(&job).map_err(|_| Refused::from(Failed::Unsupported))?;
    let folder = job_folder(&job);
    let folder = folder.is_dir().then_some(folder);
    // Windows starts its jailed child with LOW's own spawner, not as a `Command`.
    #[cfg(windows)]
    if let Some(out) = folder
        && let Some(talked) = crate::jail::talk(
            &program.exe,
            &program.args,
            job_src(&job),
            out,
            &line,
            limit,
            on,
        )
        .await
    {
        match talked {
            Ok(answer) => return answer,
            Err(said) => crate::jail::give_up(&said),
        }
    }
    if let Some(out) = folder
        && let Some(jailed) = crate::jail::command(&program.exe, &program.args, job_src(&job), out)
    {
        match talk(jailed.cmd, &jailed.env, folder, &line, limit, on).await {
            Talked::Wrapper(said) => crate::jail::give_up(&said),
            Talked::Answer(a) => return a,
        }
    }
    let mut cmd = tokio::process::Command::new(&program.exe);
    cmd.args(&program.args);
    match talk(cmd, &[], folder, &line, limit, on).await {
        Talked::Answer(a) => a,
        Talked::Wrapper(_) => Err(Failed::Crashed.into()),
    }
}

/// How a child ended.
enum Talked {
    Answer(Result<Done, Refused>),
    /// The sandbox failed before the reader ran: the first line it said.
    Wrapper(String),
}

/// Start `cmd` as a reader child in `dir`, with only `env` beside [`ENV`] and what the OS
/// needs; send it `line`, hear its progress and answer.
async fn talk(
    mut cmd: tokio::process::Command,
    env: &[(&str, String)],
    dir: Option<&Path>,
    line: &str,
    limit: Duration,
    on: &(dyn Fn(StageProgress) + Send + Sync),
) -> Talked {
    cmd.env_clear()
        .env(ENV, "1")
        .envs(env.iter().map(|(k, v)| (*k, v)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // What the OS needs to start a process, and nothing else of the host's environment.
    for keep in ["SystemRoot", "SYSTEMROOT", "windir"] {
        if let Some(v) = std::env::var_os(keep) {
            cmd.env(keep, v);
        }
    }
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    let Ok(mut child) = cmd.spawn() else {
        return Talked::Answer(Err(Failed::Crashed.into()));
    };
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let answer = async {
        if let Some(mut stdin) = stdin {
            // A child that dies first closes the pipe; its answer (none) tells.
            let _ = stdin.write_all(format!("{line}\n").as_bytes()).await;
            let _ = stdin.shutdown().await;
        }
        let mut answer = None;
        if let Some(stdout) = stdout {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                match parse_line(&l) {
                    Some(Line::Progress(p)) => on(p),
                    Some(Line::Answer(a)) => answer = Some(a),
                    None => {}
                }
            }
        }
        answer
    };
    // The first line of stderr, for the wrapper's own error; the rest is drained.
    let first_err = async {
        let mut head = String::new();
        if let Some(stderr) = stderr {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                if head.is_empty() {
                    head = l.chars().take(200).collect();
                }
            }
        }
        head
    };
    let talked = tokio::time::timeout(limit, async { tokio::join!(answer, first_err) }).await;
    match talked {
        Ok((answer, err)) => {
            let status = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            let code = match status {
                Ok(Ok(s)) => s.code(),
                _ => {
                    let _ = child.kill().await;
                    None
                }
            };
            match answer {
                Some(a) => Talked::Answer(a),
                None if crate::jail::wrapper_failed(code, &err) => Talked::Wrapper(err),
                None => Talked::Answer(Err(Failed::Crashed.into())),
            }
        }
        Err(_) => {
            let _ = child.kill().await;
            Talked::Answer(Err(Failed::TimedOut.into()))
        }
    }
}

fn job_src(job: &Job) -> &Path {
    match job {
        Job::Image { src, .. }
        | Job::Pdf { src, .. }
        | Job::PdfPages { src, .. }
        | Job::Office { src, .. } => src,
    }
}

fn job_folder(job: &Job) -> &Path {
    match job {
        Job::Image { out, .. }
        | Job::Pdf { out, .. }
        | Job::PdfPages { out, .. }
        | Job::Office { out, .. } => out,
    }
}

/// The two places a reader child may run in (plan 9.2): a counting semaphore of our own,
/// as this crate's `tokio` has no `sync`.
mod slots {
    use super::MAX_CHILDREN;
    use std::future::poll_fn;
    use std::sync::Mutex;
    use std::task::{Poll, Waker};

    struct Slots {
        busy: usize,
        waiting: Vec<Waker>,
    }

    static SLOTS: Mutex<Slots> = Mutex::new(Slots {
        busy: 0,
        waiting: Vec::new(),
    });

    pub(super) struct Slot;

    impl Drop for Slot {
        fn drop(&mut self) {
            let woken = {
                let mut s = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
                s.busy = s.busy.saturating_sub(1);
                std::mem::take(&mut s.waiting)
            };
            // Every waiter polls again; the first to get there takes the slot.
            for w in woken {
                w.wake();
            }
        }
    }

    pub(super) async fn acquire() -> Slot {
        poll_fn(|cx| {
            let mut s = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            if s.busy < MAX_CHILDREN {
                s.busy += 1;
                Poll::Ready(Slot)
            } else {
                s.waiting.push(cx.waker().clone());
                Poll::Pending
            }
        })
        .await
    }
}

/// Throttles a reader's progress to about four lines a second, and always says the last.
pub(crate) struct Throttle<'a> {
    on: &'a dyn Fn(StageProgress),
    last: Option<std::time::Instant>,
}

impl<'a> Throttle<'a> {
    pub(crate) fn new(on: &'a dyn Fn(StageProgress)) -> Throttle<'a> {
        Throttle { on, last: None }
    }

    pub(crate) fn tell(&mut self, phase: low_types::StagePhase, done: u32, total: u32) {
        let now = std::time::Instant::now();
        let due = self
            .last
            .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(250));
        if due || done == total {
            self.last = Some(now);
            (self.on)(StageProgress {
                phase,
                done: Some(done),
                total: Some(total),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_one_line_as_the_module_says() {
        let done = Done {
            media_type: None,
            facts: FileFacts {
                pages: Some(120),
                text_layer: Some(true),
                text_bytes: Some(318_800),
                ..FileFacts::default()
            },
            files: BTreeMap::from([("text".into(), "text.txt".into())]),
        };
        let line = answer_line(&Ok(done.clone()));
        assert_eq!(
            line,
            r#"{"ok":true,"pages":120,"text_layer":true,"text_bytes":318800,"files":{"text":"text.txt"}}"#
        );
        assert_eq!(parse_line(&line), Some(Line::Answer(Ok(done))));
        let line = answer_line(&Err(Failed::Encrypted));
        assert_eq!(line, r#"{"ok":false,"why":"encrypted"}"#);
        assert_eq!(
            parse_line(&line),
            Some(Line::Answer(Err(Failed::Encrypted.into())))
        );
        let refused = Refused {
            why: Failed::TooLarge,
            facts: FileFacts {
                pages: Some(3000),
                ..FileFacts::default()
            },
        };
        let line = full_answer_line(&Err(refused.clone()));
        assert_eq!(line, r#"{"ok":false,"why":"too_large","pages":3000}"#);
        assert_eq!(parse_line(&line), Some(Line::Answer(Err(refused.clone()))));
        assert_eq!(
            refused.unreadable(),
            Unreadable::TooManyPages { pages: 3000 }
        );
        let p = StageProgress {
            phase: low_types::StagePhase::Reading,
            done: Some(37),
            total: Some(120),
        };
        assert_eq!(
            progress_line(&p),
            r#"{"progress":{"phase":"reading","done":37,"total":120}}"#
        );
        assert_eq!(parse_line(&progress_line(&p)), Some(Line::Progress(p)));
        assert_eq!(parse_line("garbage"), None);
    }

    #[test]
    fn jobs_have_their_time_limits() {
        let job = Job::PdfPages {
            src: "s".into(),
            out: "o".into(),
            pages: [3, 5],
            edge: 1568,
        };
        assert_eq!(job.limit(), Duration::from_secs(11));
        let s = serde_json::to_string(&job).unwrap();
        assert!(s.starts_with(r#"{"job":"pdf_pages""#), "{s}");
        assert_eq!(serde_json::from_str::<Job>(&s).unwrap(), job);
    }
}
