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
//! ```

use low_types::{FileFacts, FileKind, StageProgress};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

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
    /// thumbnail (`thumb`) when asked, and each of `forms` (`img-<edge>`).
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

#[derive(Serialize, Deserialize)]
struct Progress {
    progress: StageProgress,
}

#[derive(Serialize, Deserialize)]
struct Refusal {
    ok: bool,
    why: Failed,
}

/// The answer line for `result`.
pub fn answer_line(result: &Result<Done, Failed>) -> String {
    match result {
        Ok(done) => {
            // `{"ok":true,` then the fields in their declared order.
            let body = serde_json::to_string(done).unwrap_or_else(|_| "{}".into());
            match body.strip_prefix('{') {
                Some("}") | None => r#"{"ok":true}"#.into(),
                Some(rest) => format!(r#"{{"ok":true,{rest}"#),
            }
        }
        Err(why) => serde_json::to_string(&Refusal {
            ok: false,
            why: *why,
        })
        .unwrap_or_default(),
    }
}

/// A line the child wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Progress(StageProgress),
    Answer(Result<Done, Failed>),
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
            .map(|r| Line::Answer(Err(r.why))),
    }
}

/// The progress line for `p`.
pub fn progress_line(p: &StageProgress) -> String {
    serde_json::to_string(&Progress { progress: *p }).unwrap_or_default()
}

/// First in `main`: when this process is a reader child ([`ENV`] is set), do the one job
/// on stdin and answer; the caller returns the code at once. `None`: not a child.
pub fn child() -> Option<ExitCode> {
    std::env::var_os(ENV)?;
    let mut line = String::new();
    let result = match std::io::stdin().read_line(&mut line) {
        Ok(_) => match serde_json::from_str::<Job>(line.trim()) {
            Ok(job) => perform(job, &|p| println!("{}", progress_line(&p))),
            Err(_) => Err(Failed::Unsupported),
        },
        Err(_) => Err(Failed::Crashed),
    };
    println!("{}", answer_line(&result));
    Some(ExitCode::SUCCESS)
}

/// Does one job in this process. Only the child calls it.
fn perform(job: Job, on: &dyn Fn(StageProgress)) -> Result<Done, Failed> {
    let _ = (job, on);
    // Not built yet (ATTACH, steps 3, 5, 6, 7).
    Err(Failed::Unsupported)
}

/// Runs `job` in a reader child, killed after `limit`; `on` hears its progress.
pub async fn run(
    job: Job,
    limit: Duration,
    on: &(dyn Fn(StageProgress) + Send + Sync),
) -> Result<Done, Failed> {
    let _ = (job, limit, on);
    // Not built yet (ATTACH, step 2).
    Err(Failed::Unsupported)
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
            Some(Line::Answer(Err(Failed::Encrypted)))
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
