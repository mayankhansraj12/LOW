//! Tools the model can call.
//!
//! The tool set and its descriptions are fixed for an epoch (changing them would break the
//! cached prefix). Small local models get the "lean" descriptions. Tools from outside LOW
//! (MCP servers) come from a [`ToolSource`], read again when an epoch starts.

mod bash;
mod bash_kill;
mod bash_output;
mod edit;
mod fetch;
mod fs;
mod grep;
mod meta;
mod skill;
mod task;
mod todo;

pub use bash::Bash;
pub use bash_kill::BashKill;
pub use bash_output::BashOutput;
pub use edit::Edit;
pub use fetch::Fetch;
pub use fs::{Glob, Read, Write};
pub use grep::Grep;
pub use meta::{Ask, ExitPlan};
pub use skill::{Recall, SkillTool, recall_handle};
pub use task::Task;
pub use todo::{TodoTool, number as todo_number, render as todo_render};

use async_trait::async_trait;
use low_types::{Level, PreviewKind, Todo, ToolKind, ToolSpec};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// Short descriptions for local models (every token costs reading time).
    Lean,
    /// Fuller guidance for cloud models.
    Full,
}

/// Identity of a file's contents at a point in time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub mtime: Option<SystemTime>,
}

impl FileStamp {
    pub fn of(path: &Path) -> Option<Self> {
        let md = std::fs::metadata(path).ok()?;
        Some(Self {
            len: md.len(),
            mtime: md.modified().ok(),
        })
    }
}

/// A file change, recorded so it can be rewound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: PathBuf,
    /// sha256 of the content before the change (`None` = the file did not exist).
    pub pre: Option<String>,
    pub call_id: String,
    /// The user put the file back as it was before the session changed it.
    pub revert: bool,
    /// The file's permission bits before the change (Unix), so a rewind or a revert that
    /// creates it again restores them. `None`: it did not exist, on Windows, or recorded by
    /// a version that did not keep them.
    pub mode: Option<u32>,
    /// The path was a symbolic link before the change, to this target: a rewind makes the
    /// link again (lane F5). `None`: it was not a link, or recorded before links were kept.
    pub link: Option<PathBuf>,
    /// The content before the change was not kept (larger than `[rewind] max_file_mb`, or
    /// unreadable): its size in bytes. A rewind cannot put this file back (lane F5).
    pub unkept: Option<u64>,
}

#[derive(Default)]
pub struct ToolState {
    /// Files the model has read (write/edit require an unchanged read first).
    pub read_files: HashMap<PathBuf, FileStamp>,
    /// Ranges already read in this epoch: (path, start, end) -> (stamp, call id).
    pub reads: HashMap<(PathBuf, usize, usize), (FileStamp, String)>,
    pub todos: Vec<Todo>,
    pub changes: Vec<FileChange>,
}

pub struct ToolCx {
    pub cwd: PathBuf,
    /// Writable roots: the workspace plus the folders in `[permissions] add_dirs`.
    pub roots: Vec<PathBuf>,
    pub spill_dir: PathBuf,
    pub snapshot_dir: PathBuf,
    pub state: Arc<Mutex<ToolState>>,
    pub cancel: CancellationToken,
    /// Default `read` window in lines (sized to reading speed).
    pub read_lines: usize,
    /// Default result limit for glob/grep.
    pub list_limit: usize,
    pub call_id: String,
    /// Live output chunks (bash) for the UI.
    pub live: Option<tokio::sync::mpsc::UnboundedSender<String>>,
    /// The OS sandbox shell commands run in; `None` runs them as v0.1 did.
    pub sandbox: Option<Arc<crate::sandbox::Sandbox>>,
    /// The session's shell: what `bash` runs commands in.
    pub shell: Arc<crate::shell::ShellSpec>,
    /// The session's background commands (`bash_output`, `bash_kill`); `None` where they
    /// cannot be started (a sub-agent).
    pub procs: Option<Arc<crate::procs::ProcTable>>,
    /// The session's command checkpoints, around each `bash` command; `None`: commands
    /// are not tracked.
    pub checkpoint: Option<Arc<crate::checkpoint::Checkpoints>>,
}

impl ToolCx {
    pub fn resolve(&self, p: &str) -> PathBuf {
        resolve(&self.cwd, p)
    }

    /// Store a file's current content (if any) so the change can be rewound.
    pub fn snapshot(&self, path: &Path) -> Result<(), ToolError> {
        let pre = crate::changes::save(&self.snapshot_dir, path)?;
        self.state.lock().unwrap().changes.push(FileChange {
            path: path.to_path_buf(),
            pre,
            call_id: self.call_id.clone(),
            revert: false,
            mode: crate::changes::mode_of(path),
            link: None,
            unkept: None,
        });
        Ok(())
    }

    /// The model must have read a file (and it must be unchanged) before modifying it.
    pub fn require_fresh_read(&self, path: &Path) -> Result<(), ToolError> {
        if !path.exists() {
            return Ok(());
        }
        let st = self.state.lock().unwrap();
        match (st.read_files.get(path), FileStamp::of(path)) {
            (Some(seen), Some(now)) if *seen == now => Ok(()),
            (Some(_), _) => Err(ToolError::Invalid(format!(
                "{} changed since you read it; read it again before editing",
                display(path, &self.cwd)
            ))),
            (None, _) => Err(ToolError::Invalid(format!(
                "read {} before modifying it",
                display(path, &self.cwd)
            ))),
        }
    }

    pub fn mark_read(&self, path: &Path) {
        if let Some(stamp) = FileStamp::of(path) {
            self.state
                .lock()
                .unwrap()
                .read_files
                .insert(path.to_path_buf(), stamp);
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Debug, Default)]
pub struct ToolOutput {
    pub text: String,
    pub is_error: bool,
    /// Short detail for the transcript, e.g. `212 lines`.
    pub detail: Option<String>,
    pub todos: Option<Vec<Todo>>,
    /// A read of a file's lines: which ones it shows.
    pub lines: Option<Lines>,
    /// A read of an image file (PNG, JPEG, GIF, WebP): the file, which the engine sends
    /// as the image itself where the model reads images, and `text` is its facts.
    pub image: Option<PathBuf>,
}

/// The lines of a file a read shows: the first and last (from 1), and how many it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    pub first: usize,
    pub last: usize,
    pub total: usize,
}

impl ToolOutput {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Default::default()
        }
    }
    pub fn with_detail(mut self, d: impl Into<String>) -> Self {
        self.detail = Some(d.into());
        self
    }
    pub fn with_lines(mut self, first: usize, last: usize, total: usize) -> Self {
        self.lines = Some(Lines { first, last, total });
        self
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    /// Bad input: shown to the model so it can correct itself.
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Failed(String),
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

#[async_trait]
pub trait Tool: Send + Sync {
    /// The name the model calls it by (`read`, `mcp__tracker__create_issue`).
    fn name(&self) -> &str;
    fn kind(&self) -> ToolKind;
    fn spec(&self, profile: Profile) -> ToolSpec;
    /// e.g. `read src/lib.rs:1-150`; frontends title a call rebuilt from a session log the
    /// same way ([`low_types::tool_title`]).
    fn title(&self, input: &Value) -> String {
        low_types::tool_title(self.name(), input)
    }
    /// What the model said the call does, in its own words ("Run the parser tests"): the
    /// row's label, with the title under it. `None` for a tool that takes no such words.
    fn label(&self, _input: &Value) -> Option<String> {
        None
    }
    /// Paths this call touches, for the permission path guard.
    fn paths(&self, _input: &Value, _cwd: &Path) -> Vec<PathBuf> {
        Vec::new()
    }
    fn preview(&self, _input: &Value, _cx: &ToolCx) -> Option<(PreviewKind, String)> {
        None
    }
    /// The tool name permission rules and hooks' `match` use for it, and the text their
    /// pattern is matched against, when that is not the call's name and its command, URL
    /// or paths: `("mcp", "tracker:create_issue")` for an MCP tool.
    fn rule_subject(&self, _input: &Value) -> Option<(&'static str, String)> {
        None
    }
    /// The MCP server it comes from (`tracker`), for a tool of a [`ToolSource`].
    fn server(&self) -> Option<&str> {
        None
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError>;
}

/// The tools a [`ToolSource`] offers for one profile, and the [`ToolSource::stamp`] they
/// were read at.
#[derive(Clone, Default)]
pub struct ToolSet {
    pub tools: Vec<Arc<dyn Tool>>,
    pub stamp: u64,
}

/// Tools from outside LOW: an MCP server's. The engine reads them when an epoch starts
/// and keeps them for the epoch, so the cached prefix holds.
#[async_trait]
pub trait ToolSource: Send + Sync {
    /// The tools as known now, from caches only: no process starts and nothing waits on
    /// the network. In a fixed order.
    fn tools(&self, profile: Profile) -> ToolSet;
    /// Bumped whenever [`ToolSource::tools`] would answer differently.
    fn stamp(&self) -> u64;
    /// Some tools have never been listed, so the first turn of an epoch should
    /// [`ToolSource::list`] before it sends anything.
    fn wants_listing(&self) -> bool;
    /// List what has not been listed (this may start servers), bounded by their start
    /// timeouts and `cancel`. Notices for the user, such as a server that did not start.
    async fn list(&self, cancel: &CancellationToken) -> Vec<(Level, String)>;
}

/// All built-in tools, sorted by name (the order is part of the cached prefix).
pub fn registry() -> Vec<Arc<dyn Tool>> {
    let mut v: Vec<Arc<dyn Tool>> = vec![
        Arc::new(Ask),
        Arc::new(Bash),
        Arc::new(BashKill),
        Arc::new(BashOutput),
        Arc::new(Edit),
        Arc::new(ExitPlan),
        Arc::new(Fetch),
        Arc::new(Glob),
        Arc::new(Grep),
        Arc::new(Read),
        Arc::new(Recall),
        Arc::new(TodoTool),
        Arc::new(Write),
    ];
    v.sort_by(|a, b| a.name().cmp(b.name()));
    v
}

/// The built-in tools a session of `profile` offers, sorted by name: those its `tools`
/// name (every one when it names none), `recall`, which only reads the conversation, and
/// `bash_output` and `bash_kill` exactly where `bash` is (plan-windows-shell 2.3).
pub fn registry_for(profile: &crate::profiles::ProfileSpec) -> Vec<Arc<dyn Tool>> {
    registry()
        .into_iter()
        .filter(|t| match t.name() {
            "recall" => true,
            "bash_output" | "bash_kill" => profile.offers("bash"),
            name => profile.offers(name),
        })
        .collect()
}

/// The longest label kept, in characters; a longer one is cut at a word, with "…".
pub const LABEL_CHARS: usize = 80;

/// `text` as a call's label: one line, trimmed, at most [`LABEL_CHARS`]; `None` when empty.
pub fn label_of(text: &str) -> Option<String> {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= LABEL_CHARS {
        return Some(line);
    }
    let cut: String = line.chars().take(LABEL_CHARS - 1).collect();
    let cut = match cut.rfind(' ') {
        Some(i) if i > LABEL_CHARS / 2 => &cut[..i],
        _ => &cut[..],
    };
    Some(format!("{}…", cut.trim_end()))
}

pub fn specs(tools: &[Arc<dyn Tool>], profile: Profile) -> Vec<ToolSpec> {
    tools.iter().map(|t| t.spec(profile)).collect()
}

/// Deserialize tool input, with an error that shows the expected form.
pub fn parse_input<T: DeserializeOwned>(input: &Value, example: &str) -> Result<T, ToolError> {
    serde_json::from_value(input.clone())
        .map_err(|e| ToolError::Invalid(format!("invalid arguments ({e}); expected {example}")))
}

/// Best-effort repair of malformed tool-call JSON from small models.
pub fn repair_json(raw: &str) -> Option<Value> {
    let mut s = raw.trim().to_string();
    // Strip code fences.
    if s.starts_with("```") {
        s = s
            .trim_start_matches("```json")
            .trim_start_matches("```")
            .trim_end_matches("```")
            .trim()
            .to_string();
    }
    if let Ok(v) = serde_json::from_str::<Value>(&s) {
        return Some(v);
    }
    // Remove trailing commas before } or ].
    let mut cleaned = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut in_str = false;
    let mut escape = false;
    for (i, &c) in chars.iter().enumerate() {
        if in_str {
            cleaned.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if c == '"' {
            in_str = true;
        }
        if c == ',' {
            let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
            if matches!(next, Some('}') | Some(']')) {
                continue;
            }
        }
        cleaned.push(c);
    }
    if let Ok(v) = serde_json::from_str::<Value>(&cleaned) {
        return Some(v);
    }
    // Close an unterminated string and unbalanced brackets.
    let mut stack = Vec::new();
    let mut in_str = false;
    let mut escape = false;
    for c in cleaned.chars() {
        if in_str {
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => stack.push('}'),
            '[' => stack.push(']'),
            '}' | ']' => {
                stack.pop();
            }
            _ => {}
        }
    }
    let mut fixed = cleaned;
    if in_str {
        fixed.push('"');
    }
    while let Some(c) = stack.pop() {
        fixed.push(c);
    }
    serde_json::from_str(&fixed).ok()
}

/// Expand `~`, make relative paths absolute against `cwd`, and normalise `.`/`..` lexically.
pub fn resolve(cwd: &Path, p: &str) -> PathBuf {
    let p = p.trim();
    let raw = if let Some(rest) = p.strip_prefix("~/") {
        std::env::home_dir()
            .map(|h| h.join(rest))
            .unwrap_or_else(|| PathBuf::from(p))
    } else if p == "~" {
        std::env::home_dir().unwrap_or_else(|| PathBuf::from(p))
    } else {
        let pb = PathBuf::from(p);
        if pb.is_absolute() { pb } else { cwd.join(pb) }
    };
    let mut out = PathBuf::new();
    for comp in raw.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Path relative to cwd when inside it, else absolute (for messages to the model). A
/// relative one has `/` between its parts on every system, as rules, rows and the wire
/// spell paths (Windows takes `/` as well as `\`); an absolute one is the system's own.
pub fn display(path: &Path, cwd: &Path) -> String {
    match path.strip_prefix(cwd) {
        Ok(rel) if !rel.as_os_str().is_empty() && cfg!(windows) => {
            rel.display().to_string().replace('\\', "/")
        }
        Ok(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
        Ok(_) => ".".into(),
        Err(_) => path.display().to_string(),
    }
}

pub(crate) fn str_field<'a>(input: &'a Value, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or("")
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;

    pub fn cx(dir: &Path) -> ToolCx {
        ToolCx {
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
            sandbox: None,
            shell: Default::default(),
            procs: None,
            checkpoint: None,
        }
    }

    pub fn tempdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-test-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_common_json_mistakes() {
        assert_eq!(repair_json(r#"{"path": "a.rs",}"#).unwrap()["path"], "a.rs");
        assert_eq!(repair_json(r#"{"path": "a.rs""#).unwrap()["path"], "a.rs");
        assert_eq!(
            repair_json("```json\n{\"a\": [1, 2,]}\n```").unwrap()["a"][1],
            2
        );
        assert_eq!(
            repair_json(r#"{"command": "echo \"hi\""#).unwrap()["command"],
            "echo \"hi\""
        );
        assert!(repair_json("not json at all").is_none());
    }

    #[test]
    fn resolves_paths_lexically() {
        let cwd = Path::new("/work/proj");
        assert_eq!(
            resolve(cwd, "src/../lib.rs"),
            PathBuf::from("/work/proj/lib.rs")
        );
        assert_eq!(resolve(cwd, "/etc/hosts"), PathBuf::from("/etc/hosts"));
        assert_eq!(resolve(cwd, "../../x"), PathBuf::from("/x"));
        assert_eq!(display(Path::new("/work/proj/src/a.rs"), cwd), "src/a.rs");
    }

    #[test]
    fn task_is_a_meta_tool_outside_the_registry() {
        assert!(registry().iter().all(|t| t.name() != "task"));
        let spec = Task.spec(Profile::Full);
        assert_eq!(spec.name, "task");
        assert_eq!(Task.kind(), ToolKind::Meta);
        assert_eq!(
            spec.input_schema["required"],
            serde_json::json!(["description", "prompt"])
        );
        assert_eq!(
            Task.title(&serde_json::json!({"description": "Find the parser"})),
            "task Find the parser"
        );
    }

    #[test]
    fn a_profile_offers_the_tools_it_names_and_recall() {
        let names = |p: &crate::profiles::ProfileSpec| {
            registry_for(p)
                .iter()
                .map(|t| t.name().to_string())
                .collect::<Vec<_>>()
        };
        let all: Vec<String> = registry().iter().map(|t| t.name().to_string()).collect();
        assert_eq!(names(&crate::profiles::ProfileSpec::default()), all);
        let mut reader = crate::profiles::ProfileSpec::default();
        reader.info.tools = ["read", "glob", "grep", "fetch", "todo", "ask", "write"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            names(&reader),
            [
                "ask", "fetch", "glob", "grep", "read", "recall", "todo", "write"
            ]
        );
    }

    #[test]
    fn the_background_tools_ride_with_bash() {
        let names = |tools: &[&str]| {
            let mut p = crate::profiles::ProfileSpec::default();
            p.info.tools = tools.iter().map(|t| t.to_string()).collect();
            registry_for(&p)
                .iter()
                .map(|t| t.name().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&[]),
            [
                "ask",
                "bash",
                "bash_kill",
                "bash_output",
                "edit",
                "exit_plan",
                "fetch",
                "glob",
                "grep",
                "read",
                "recall",
                "todo",
                "write"
            ]
        );
        assert_eq!(
            names(&["read", "bash"]),
            ["bash", "bash_kill", "bash_output", "read", "recall"]
        );
        // Named without `bash`, they are not offered: there is nothing to read or stop.
        assert_eq!(
            names(&["read", "bash_output", "bash_kill"]),
            ["read", "recall"]
        );
        for (p, text) in [
            (Profile::Lean, bash::BACKGROUND_PROPERTY_LEAN),
            (Profile::Full, bash::BACKGROUND_PROPERTY),
        ] {
            let bash = Bash.spec(p);
            assert_eq!(
                bash.input_schema["properties"]["background"]["description"], text,
                "{p:?}"
            );
        }
        assert!(
            Bash.spec(Profile::Full)
                .description
                .starts_with("Run a command in the shell the environment note names,")
        );
        let output = BashOutput.spec(Profile::Full);
        assert_eq!(output.name, "bash_output");
        assert_eq!(BashOutput.kind(), ToolKind::ReadOnly);
        assert_eq!(output.input_schema["required"], serde_json::json!(["id"]));
        let kill = BashKill.spec(Profile::Full);
        assert_eq!(kill.name, "bash_kill");
        assert_eq!(
            kill.description,
            "Stop a background command and everything it started."
        );
        assert_eq!(BashKill.kind(), ToolKind::Meta);
        for p in [Profile::Lean, Profile::Full] {
            for spec in [BashOutput.spec(p), BashKill.spec(p)] {
                assert_eq!(spec.description.lines().count(), 1, "{spec:?}");
            }
        }
    }

    #[test]
    fn registry_is_sorted_and_unique() {
        let tools = registry();
        let names: Vec<&str> = tools.iter().map(|t| t.name()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(names, sorted);
    }
}
