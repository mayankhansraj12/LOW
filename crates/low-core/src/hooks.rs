//! Hooks: commands from `[hooks]` that run before and after tool calls and when a turn
//! ends (docs/hooks.md). A pre-tool hook that exits with 2 blocks the call before its
//! permission check; a post-tool hook that exits with 2 adds its stderr to the result.
//! A hook can never allow a call.
//!
//! Each hook runs with `sh -c` (`cmd /C` on Windows) in the project folder, in a process
//! group of its own, with the environment `bash` gets (secrets removed) plus
//! `LOW_HOOK_EVENT`, `LOW_PROJECT_DIR` and `LOW_SESSION_ID`. Its stdin is one JSON object
//! and a newline, then EOF. Any other exit, a timeout, or a command that cannot start is a
//! warning, and LOW goes on. A timeout or an interrupt kills the hook's process group.
//! Hooks are not sandboxed.

use crate::config::{Config, HooksConfig};
use crate::permissions::{Rule, rule_matches};
use crate::tools::Tool;
use async_trait::async_trait;
use low_types::{PermissionMode, SessionId, StopReason};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

/// A tool call, as hooks see it.
pub struct HookCall<'a> {
    pub session: &'a SessionId,
    /// The name the model called (`bash`, `mcp__tracker__create_issue`).
    pub tool: &'a str,
    /// The call's id.
    pub call: &'a str,
    pub title: &'a str,
    pub input: &'a Value,
    /// The tool itself, for `match` rules ([`crate::permissions::rule_matches`]).
    pub subject: &'a dyn Tool,
    /// The sub-agent that makes the call, by its task's description.
    pub agent: Option<&'a str>,
    /// The session's permission mode now.
    pub mode: PermissionMode,
}

/// What the pre-tool hooks decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pre {
    /// Run the call (it still needs its permission). Warnings for hooks that failed.
    Continue { warnings: Vec<String> },
    /// Do not run it; `reason` is the call's result for the model.
    Block { reason: String },
}

/// What the post-tool hooks said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Post {
    /// Added to the result the model reads.
    pub feedback: Option<String>,
    pub warnings: Vec<String>,
}

/// A session's hooks.
#[async_trait]
pub trait Hooks: Send + Sync {
    async fn pre_tool(&self, c: &HookCall<'_>, cancel: &CancellationToken) -> Pre;
    async fn post_tool(
        &self,
        c: &HookCall<'_>,
        ok: bool,
        output: &str,
        elapsed_ms: u64,
        cancel: &CancellationToken,
    ) -> Post;
    /// When a turn ends; warnings for hooks that failed.
    async fn on_stop(
        &self,
        session: &SessionId,
        reason: &StopReason,
        turn: u32,
        last: &str,
        cancel: &CancellationToken,
    ) -> Vec<String>;
}

/// The hooks of a session in `cwd` (its config holds the project's when they are
/// approved), or `None` when there are none. The session and its mode come with each call,
/// since a new session's id is chosen by its engine and the mode changes.
pub fn from_config(cfg: &Config, cwd: &Path) -> Option<Arc<dyn Hooks>> {
    if cfg.hooks.is_empty() {
        return None;
    }
    Some(Arc::new(CommandHooks::new(&cfg.hooks, cwd)))
}

/// A hook's time limit when `timeout_secs` is left out, and the most it may be.
pub const DEFAULT_TIMEOUT_SECS: u32 = 30;
pub const MAX_TIMEOUT_SECS: u32 = 600;
/// How much of a hook's stdout and of its stderr is kept.
pub const MAX_CAPTURE: usize = 64 * 1024;
/// How much of a call's output a post-tool hook gets, and of the turn's last answer a stop
/// hook gets.
pub const MAX_OUTPUT: usize = 16 * 1024;
pub const MAX_LAST_MESSAGE: usize = 4 * 1024;
/// How much of a blocking hook's stderr the model reads, and of its command.
pub const MAX_REASON: usize = 2 * 1024;
const MAX_COMMAND: usize = 60;
/// How much of a failed hook's stderr its warning quotes.
const MAX_WARNING: usize = 300;

/// The events, as `LOW_HOOK_EVENT` and the stdin's `event` name them.
const PRE: &str = "pre_tool_use";
const POST: &str = "post_tool_use";
const STOP: &str = "stop";

/// One hook, ready to run.
#[derive(Clone, Debug)]
struct Spec {
    /// `match` as written, and parsed. `Err` when it is no rule: the hook never runs, and
    /// each call it would have seen warns.
    matcher: Option<Result<Rule, String>>,
    command: String,
    timeout: Duration,
}

impl Spec {
    fn of(h: &crate::config::Hook) -> Spec {
        let secs = h
            .timeout_secs
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(1, MAX_TIMEOUT_SECS);
        Spec {
            matcher: h
                .matcher
                .as_deref()
                .map(|m| Rule::parse(m).ok_or_else(|| m.to_string())),
            command: h.command.clone(),
            timeout: Duration::from_secs(secs.into()),
        }
    }
}

/// The hooks of `[hooks]`, run as commands.
pub struct CommandHooks {
    pre: Vec<Spec>,
    post: Vec<Spec>,
    stop: Vec<Spec>,
    dir: PathBuf,
}

impl CommandHooks {
    pub fn new(cfg: &HooksConfig, dir: &Path) -> CommandHooks {
        CommandHooks {
            pre: cfg.pre_tool_use.iter().map(Spec::of).collect(),
            post: cfg.post_tool_use.iter().map(Spec::of).collect(),
            stop: cfg.stop.iter().map(Spec::of).collect(),
            dir: dir.to_path_buf(),
        }
    }

    /// Whether `spec` is for this call; `Err` with a warning when its `match` is no rule.
    fn applies(&self, event: &str, spec: &Spec, c: &HookCall<'_>) -> Result<bool, String> {
        match &spec.matcher {
            None => Ok(true),
            Some(Ok(rule)) => Ok(rule_matches(rule, c.subject, c.input, &self.dir)),
            Some(Err(raw)) => Err(format!(
                "The {event} hook `{}` was skipped: `match = \"{raw}\"` is not a rule like bash(git push*).",
                short(&spec.command, MAX_COMMAND)
            )),
        }
    }
}

/// What a pre-tool or post-tool hook reads on stdin.
#[derive(Serialize)]
struct CallInput<'a> {
    event: &'a str,
    session: &'a str,
    cwd: String,
    mode: PermissionMode,
    tool: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    mcp: Option<McpName>,
    call: &'a str,
    title: &'a str,
    input: &'a Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_truncated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elapsed_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent: Option<&'a str>,
}

#[derive(Serialize)]
struct McpName {
    server: String,
    tool: String,
}

/// What a stop hook reads on stdin.
#[derive(Serialize)]
struct StopInput<'a> {
    event: &'a str,
    session: &'a str,
    cwd: String,
    reason: String,
    turn: u32,
    last_message: &'a str,
}

impl<'a> CallInput<'a> {
    fn of(event: &'a str, cwd: String, c: &'a HookCall<'a>) -> CallInput<'a> {
        let mcp = c
            .subject
            .rule_subject(c.input)
            .filter(|(kind, _)| *kind == "mcp")
            .and_then(|(_, name)| {
                let (server, tool) = name.split_once(':')?;
                Some(McpName {
                    server: server.to_string(),
                    tool: tool.to_string(),
                })
            });
        CallInput {
            event,
            session: &c.session.0,
            cwd,
            mode: c.mode,
            tool: c.tool,
            mcp,
            call: c.call,
            title: c.title,
            input: c.input,
            ok: None,
            output: None,
            output_truncated: None,
            elapsed_ms: None,
            agent: c.agent,
        }
    }
}

/// The stdin of a pre-tool hook (also for tests and docs/hooks.md).
pub fn pre_input(cwd: &Path, c: &HookCall<'_>) -> String {
    let input = CallInput::of(PRE, cwd.display().to_string(), c);
    serde_json::to_string(&input).unwrap_or_default()
}

/// The stdin of a post-tool hook.
pub fn post_input(cwd: &Path, c: &HookCall<'_>, ok: bool, output: &str, elapsed_ms: u64) -> String {
    let head = short_bytes(output, MAX_OUTPUT);
    let mut input = CallInput::of(POST, cwd.display().to_string(), c);
    input.ok = Some(ok);
    input.output = Some(head);
    input.output_truncated = Some(head.len() < output.len());
    input.elapsed_ms = Some(elapsed_ms);
    serde_json::to_string(&input).unwrap_or_default()
}

/// The stdin of a stop hook.
pub fn stop_input(
    cwd: &Path,
    session: &SessionId,
    reason: &StopReason,
    turn: u32,
    last: &str,
) -> String {
    let input = StopInput {
        event: STOP,
        session: &session.0,
        cwd: cwd.display().to_string(),
        reason: reason_name(reason),
        turn,
        last_message: short_bytes(last, MAX_LAST_MESSAGE),
    };
    serde_json::to_string(&input).unwrap_or_default()
}

/// `end_turn`, `max_tokens`, `interrupted`, ...
fn reason_name(reason: &StopReason) -> String {
    serde_json::to_value(reason)
        .ok()
        .and_then(|v| v.get("reason").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| "other".into())
}

#[async_trait]
impl Hooks for CommandHooks {
    async fn pre_tool(&self, c: &HookCall<'_>, cancel: &CancellationToken) -> Pre {
        let mut warnings = Vec::new();
        let mut stdin = None;
        for spec in &self.pre {
            if cancel.is_cancelled() {
                break;
            }
            match self.applies(PRE, spec, c) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(w) => {
                    warnings.push(w);
                    continue;
                }
            }
            let input = stdin.get_or_insert_with(|| pre_input(&self.dir, c));
            match run(spec, PRE, &self.dir, c.session, input, cancel).await {
                Ran::Exit(0, _) => {}
                Ran::Exit(2, stderr) => {
                    let command = short(&spec.command, MAX_COMMAND);
                    let said = short_bytes(stderr.trim(), MAX_REASON);
                    let reason = if said.is_empty() {
                        format!("Blocked by a hook (`{command}`).")
                    } else {
                        format!("Blocked by a hook (`{command}`): {said}")
                    };
                    return Pre::Block { reason };
                }
                Ran::Cancelled => break,
                other => warnings.push(other.warning(PRE, spec)),
            }
        }
        Pre::Continue { warnings }
    }

    async fn post_tool(
        &self,
        c: &HookCall<'_>,
        ok: bool,
        output: &str,
        elapsed_ms: u64,
        cancel: &CancellationToken,
    ) -> Post {
        let mut post = Post::default();
        let mut feedback: Vec<String> = Vec::new();
        let mut stdin = None;
        for spec in &self.post {
            if cancel.is_cancelled() {
                break;
            }
            match self.applies(POST, spec, c) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(w) => {
                    post.warnings.push(w);
                    continue;
                }
            }
            let input =
                stdin.get_or_insert_with(|| post_input(&self.dir, c, ok, output, elapsed_ms));
            match run(spec, POST, &self.dir, c.session, input, cancel).await {
                Ran::Exit(0, _) => {}
                Ran::Exit(2, stderr) => {
                    let said = short_bytes(stderr.trim(), MAX_REASON);
                    if !said.is_empty() {
                        feedback.push(said.to_string());
                    }
                }
                Ran::Cancelled => break,
                other => post.warnings.push(other.warning(POST, spec)),
            }
        }
        if !feedback.is_empty() {
            post.feedback = Some(feedback.join("\n[hook] "));
        }
        post
    }

    async fn on_stop(
        &self,
        session: &SessionId,
        reason: &StopReason,
        turn: u32,
        last: &str,
        cancel: &CancellationToken,
    ) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.stop.is_empty() {
            return warnings;
        }
        let input = stop_input(&self.dir, session, reason, turn, last);
        for spec in &self.stop {
            if cancel.is_cancelled() {
                break;
            }
            match run(spec, STOP, &self.dir, session, &input, cancel).await {
                Ran::Exit(0, _) => {}
                Ran::Cancelled => break,
                other => warnings.push(other.warning(STOP, spec)),
            }
        }
        warnings
    }
}

/// How a hook ended.
#[derive(Debug)]
enum Ran {
    /// Its exit code and its stderr (at most [`MAX_CAPTURE`]).
    Exit(i32, String),
    /// Killed by a signal, with its stderr.
    Signal(String),
    Timeout(Duration),
    /// The turn was interrupted; the hook was killed.
    Cancelled,
    CannotStart(String),
}

impl Ran {
    /// The notice for a hook that did not exit with 0 (nor block).
    fn warning(&self, event: &str, spec: &Spec) -> String {
        let command = short(&spec.command, MAX_COMMAND);
        let quote = |stderr: &str| {
            let s = short(stderr.trim(), MAX_WARNING);
            if s.is_empty() {
                String::new()
            } else {
                format!(": {s}")
            }
        };
        match self {
            Ran::Exit(code, stderr) => {
                format!(
                    "The {event} hook `{command}` exited with {code}{}",
                    quote(stderr)
                )
            }
            Ran::Signal(stderr) => {
                format!(
                    "The {event} hook `{command}` was killed by a signal{}",
                    quote(stderr)
                )
            }
            Ran::Timeout(t) => format!(
                "The {event} hook `{command}` took longer than {} s and was stopped",
                t.as_secs()
            ),
            Ran::CannotStart(e) => format!("The {event} hook `{command}` could not start: {e}"),
            Ran::Cancelled => format!("The {event} hook `{command}` was interrupted"),
        }
    }
}

fn shell() -> (&'static str, &'static str) {
    if cfg!(windows) {
        ("cmd", "/C")
    } else {
        ("/bin/sh", "-c")
    }
}

#[cfg(unix)]
fn kill_group(pid: u32) {
    // The hook made the group (`process_group(0)`), so its id is the hook's pid.
    unsafe {
        libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
    }
}

/// Read a stream to its end, keeping the first [`MAX_CAPTURE`] bytes.
async fn capture(mut r: impl tokio::io::AsyncRead + Unpin) -> Vec<u8> {
    let mut kept = Vec::new();
    let mut chunk = vec![0u8; 8192];
    loop {
        match r.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let room = MAX_CAPTURE.saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..n.min(room)]);
            }
        }
    }
    kept
}

/// Run one hook to its end, its time limit or `cancel`.
async fn run(
    spec: &Spec,
    event: &str,
    dir: &Path,
    session: &SessionId,
    input: &str,
    cancel: &CancellationToken,
) -> Ran {
    let (sh, flag) = shell();
    let mut cmd = tokio::process::Command::new(sh);
    cmd.arg(flag).current_dir(dir);
    // cmd reads the rest of its command line as it is: quoted as a C program's argument,
    // a hook's own quotes would reach it as `\"`.
    #[cfg(windows)]
    cmd.raw_arg(&spec.command);
    #[cfg(not(windows))]
    cmd.arg(&spec.command);
    for (k, _) in std::env::vars_os() {
        if let Some(k) = k.to_str()
            && crate::secrets::is_secret_var(k)
        {
            cmd.env_remove(k);
        }
    }
    cmd.env("LOW_HOOK_EVENT", event)
        .env("LOW_PROJECT_DIR", dir)
        .env("LOW_SESSION_ID", &session.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Ran::CannotStart(e.to_string()),
    };
    #[cfg(unix)]
    let pid = child.id();
    // stdin is written on the side: a hook that never reads it must not hold LOW up.
    let writer = child.stdin.take().map(|mut w| {
        let line = format!("{input}\n");
        tokio::spawn(async move {
            let _ = w.write_all(line.as_bytes()).await;
            let _ = w.shutdown().await;
        })
    });
    let out = child.stdout.take().map(|s| tokio::spawn(capture(s)));
    let err = child.stderr.take().map(|s| tokio::spawn(capture(s)));
    enum End {
        Exited(std::io::Result<std::process::ExitStatus>),
        Timeout,
        Cancelled,
    }
    let end = tokio::select! {
        s = child.wait() => End::Exited(s),
        _ = tokio::time::sleep(spec.timeout) => End::Timeout,
        _ = cancel.cancelled() => End::Cancelled,
    };
    if !matches!(end, End::Exited(_)) {
        #[cfg(unix)]
        if let Some(pid) = pid {
            kill_group(pid);
        }
        let _ = child.kill().await;
    }
    if let Some(w) = writer {
        w.abort();
    }
    // A child the hook left running may hold the pipes open: wait a little, not for it.
    let wait = Duration::from_secs(2);
    let stderr = match err {
        Some(h) => tokio::time::timeout(wait, h)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default(),
        None => Vec::new(),
    };
    if let Some(h) = out {
        // stdout is read so the hook never blocks on a full pipe; nothing uses it yet.
        let _ = tokio::time::timeout(wait, h).await;
    }
    let stderr = String::from_utf8_lossy(&stderr).into_owned();
    match end {
        End::Exited(Ok(s)) => match s.code() {
            Some(code) => Ran::Exit(code, stderr),
            None => Ran::Signal(stderr),
        },
        End::Exited(Err(e)) => Ran::CannotStart(e.to_string()),
        End::Timeout => Ran::Timeout(spec.timeout),
        End::Cancelled => Ran::Cancelled,
    }
}

/// The first `max` characters of `s`, with `…` when cut.
fn short(s: &str, max: usize) -> String {
    let s = s.trim();
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// The first `max` bytes of `s`, cut at a character's boundary.
fn short_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_keep_characters_whole() {
        assert_eq!(short("abcdef", 3), "abc…");
        assert_eq!(short("abc", 3), "abc");
        assert_eq!(short_bytes("héllo", 2), "h");
        assert_eq!(short_bytes("héllo", 3), "hé");
    }

    #[test]
    fn stop_reasons_are_named_as_on_the_wire() {
        assert_eq!(reason_name(&StopReason::EndTurn), "end_turn");
        assert_eq!(reason_name(&StopReason::Interrupted), "interrupted");
        assert_eq!(
            reason_name(&StopReason::Other { detail: "x".into() }),
            "other"
        );
    }

    #[test]
    fn timeouts_have_a_default_and_a_ceiling() {
        let hook = |t| crate::config::Hook {
            matcher: None,
            command: "true".into(),
            timeout_secs: t,
        };
        assert_eq!(Spec::of(&hook(None)).timeout, Duration::from_secs(30));
        assert_eq!(
            Spec::of(&hook(Some(5000))).timeout,
            Duration::from_secs(600)
        );
        assert_eq!(Spec::of(&hook(Some(0))).timeout, Duration::from_secs(1));
    }

    #[test]
    fn no_hooks_is_none() {
        assert!(from_config(&Config::default(), Path::new("/tmp")).is_none());
    }
}
