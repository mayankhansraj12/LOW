//! `bash`: run a shell command (non-interactive, own process group, scrubbed environment)
//! in the session's shell ([`crate::shell::ShellSpec`]). With `background` the command
//! goes on after the call, in the session's [`ProcTable`]; a foreground one the user moves
//! there ("Keep running in the background") does too.

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, parse_input, resolve, str_field};
use crate::procs::{AT_ONCE, Limits, Meta, Proc, ProcTable};
use async_trait::async_trait;
use low_types::{PreviewKind, ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncReadExt;

const MAX_CAPTURE: usize = 8 * 1024 * 1024;

/// How long the scan before a command may take before the live view says "preparing
/// rewind…".
const PREPARING_AFTER: Duration = Duration::from_millis(300);

/// Whether the model is offered background commands: `bash`'s `background` property and
/// [`FULL_DESCRIPTION_NEXT`]. Lane FLIP turns it on together with `bash_output` and
/// `bash_kill` in `registry()`: one change of the prompt (plan-windows-shell 2.3). The
/// engine runs `background` calls either way.
pub const BACKGROUND_OFFERED: bool = false;

/// `bash`'s full description while background commands are not offered.
const FULL_DESCRIPTION: &str = "Run a shell command (bash on macOS/Linux, cmd on Windows) in the working directory and \
                 return combined stdout/stderr and the exit code. Commands are non-interactive (no stdin), each \
                 call is a fresh shell, the default timeout is 120 s (max 600 s). Prefer the read/grep/glob tools \
                 for looking at files; never scan the whole filesystem.";

/// `bash`'s full description once background commands are offered ([`BACKGROUND_OFFERED`]).
pub const FULL_DESCRIPTION_NEXT: &str = "Run a command in the shell the environment note names, in the working directory, and return its output (stdout and stderr together) and exit code. Commands are non-interactive (no stdin) and each call is a fresh shell: a `cd` or a variable does not carry to the next call. A call has a time limit (`timeout_ms`, default 120000). For a server, a watcher or anything long, set `background`. Prefer the read/grep/glob tools for looking at files; never scan the whole filesystem.";

const LEAN_DESCRIPTION: &str = "Run a shell command in the working directory and return its output. Non-interactive. Do not search the whole disk; use grep/glob.";

/// The `background` property's description, on both profiles ([`BACKGROUND_OFFERED`]).
pub const BACKGROUND_PROPERTY: &str = "Start the command and return at once with its id. Read what it prints with bash_output and stop it with bash_kill. It ends when the session closes.";

/// A sub-agent's `bash` with `background`.
pub const SUB_AGENT_REFUSAL: &str = "Sub-agents cannot start background commands; run it in the foreground or leave it to the main agent.";

pub struct Bash;

#[derive(Deserialize)]
struct BashIn {
    command: String,
    #[serde(default)]
    timeout_ms: Option<u64>,
    #[serde(default)]
    cwd: Option<String>,
    /// Run outside the OS sandbox; the permission check asks every time.
    #[serde(default)]
    outside_sandbox: bool,
    /// Start it and return at once; it goes on in the session's table.
    #[serde(default)]
    background: bool,
}

#[async_trait]
impl Tool for Bash {
    fn name(&self) -> &'static str {
        "bash"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Execute
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => LEAN_DESCRIPTION,
            Profile::Full if BACKGROUND_OFFERED => FULL_DESCRIPTION_NEXT,
            Profile::Full => FULL_DESCRIPTION,
        };
        let mut properties = json!({
            "command": {"type": "string", "description": "Command to run"},
            "timeout_ms": {"type": "integer", "description": "Timeout in milliseconds (default 120000)"},
            "cwd": {"type": "string", "description": "Directory to run in (default: working directory)"}
        });
        if profile == Profile::Full {
            properties["description"] = json!({
                "type": "string",
                "description": "What this command does, 5 to 10 words, active voice (\"Run the parser tests\"). The user sees it in place of the command."
            });
            properties["outside_sandbox"] = json!({
                "type": "boolean",
                "description": "Run outside the OS sandbox, which keeps commands from writing outside the project and from using the network. The user is asked every time; use it only when the sandbox stopped something the task needs."
            });
        }
        if BACKGROUND_OFFERED {
            properties["background"] = json!({
                "type": "boolean",
                "description": BACKGROUND_PROPERTY
            });
        }
        ToolSpec {
            name: "bash".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": properties,
                "required": ["command"]
            }),
        }
    }
    fn paths(&self, input: &Value, cwd: &Path) -> Vec<PathBuf> {
        input
            .get("cwd")
            .and_then(Value::as_str)
            .map(|d| vec![resolve(cwd, d)])
            .unwrap_or_default()
    }
    fn label(&self, input: &Value) -> Option<String> {
        super::label_of(input.get("description").and_then(Value::as_str)?)
    }
    fn preview(&self, input: &Value, _cx: &ToolCx) -> Option<(PreviewKind, String)> {
        Some((
            PreviewKind::Command,
            str_field(input, "command").to_string(),
        ))
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: BashIn = parse_input(&input, r#"{"command": "cargo test"}"#)?;
        if a.command.trim().is_empty() {
            return Err(ToolError::Invalid("command is empty".into()));
        }
        let limits = crate::procs::limits();
        let timeout = limits.timeout(a.timeout_ms);
        // A sub-agent ends in minutes: it would leave a process with no owner.
        let table = match (&cx.procs, a.background) {
            (_, false) => None,
            (None, true) => return Err(ToolError::Failed(SUB_AGENT_REFUSAL.into())),
            (Some(t), true) => {
                t.room().map_err(ToolError::Failed)?;
                Some(t.clone())
            }
        };
        let dir = a
            .cwd
            .as_deref()
            .map(|d| cx.resolve(d))
            .unwrap_or_else(|| cx.cwd.clone());
        let line = cx.shell.command_line(&a.command);
        // An approved `outside_sandbox` runs as v0.1 did (the permission check asked).
        let sandbox = cx.sandbox.as_ref().filter(|_| !a.outside_sandbox);
        if let Some(s) = sandbox {
            s.ready().await.map_err(ToolError::Failed)?;
            s.prepare().await.map_err(ToolError::Failed)?;
        }
        // In allowlist mode a new domain is asked about on this command's behalf while it
        // runs in the foreground; what was refused ends its result.
        let net = sandbox
            .filter(|_| !a.background)
            .and_then(|s| s.foreground(&cx.call_id, &format!("bash {}", a.command)));
        // What the command changes in the project, so a rewind undoes it (lane F5). Not a
        // background command's: edits made meanwhile could not be told from its own. Not
        // one the classifier calls read-only: it changes nothing to undo.
        let checkpoint = match &cx.checkpoint {
            Some(c)
                if !a.background
                    && !crate::permissions::classify_in(
                        cx.shell.dialect(),
                        &a.command,
                        &cx.cwd,
                        Some(&dir),
                    )
                    .read_only =>
            {
                let before = c.before(&cx.call_id);
                tokio::pin!(before);
                tokio::select! {
                    g = &mut before => g,
                    _ = tokio::time::sleep(PREPARING_AFTER) => {
                        // A large project's first scan: the live view says why it waits.
                        if let Some(live) = &cx.live {
                            let _ = live.send(format!("{}\n", low_view::words::PREPARING_REWIND));
                        }
                        before.await
                    }
                }
            }
            _ => None,
        };
        let setup = |cmd: &mut tokio::process::Command| {
            for (k, _) in std::env::vars_os() {
                if let Some(k) = k.to_str()
                    && crate::secrets::is_secret_var(k)
                {
                    cmd.env_remove(k);
                }
            }
            cmd.env("TERM", "dumb")
                .env("PAGER", "cat")
                .env("GIT_PAGER", "cat")
                // Sub-agents' `git status` and the like run side by side: no index refresh lock.
                .env("GIT_OPTIONAL_LOCKS", "0")
                .env("NO_COLOR", "1")
                .env("LOW_AGENT", "1")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true);
        };
        // Its own process group (unix), or no console and a Job object (Windows). The tree
        // is what a timeout or an interrupt stops; dropped with the call (the session
        // closed), it stops it too.
        let (mut child, mut tree) = match sandbox {
            Some(s) => match s.spawn(&line, &dir, setup) {
                Ok(started) => started,
                Err(crate::sandbox::SpawnError::Refused(e)) => return Err(ToolError::Failed(e)),
                Err(crate::sandbox::SpawnError::Start(e)) => {
                    // The wrapper itself did not start: never retry unsandboxed.
                    s.fail(&format!("the wrapper did not start ({e})"));
                    return Err(ToolError::Failed(format!(
                        "the sandbox did not start: {e}; commands are not run until its check passes again (`low doctor`)"
                    )));
                }
            },
            None => {
                let mut cmd = line.command(&dir);
                setup(&mut cmd);
                crate::proc::spawn(&mut cmd)
                    .map_err(|e| ToolError::Failed(format!("cannot start shell: {e}")))?
            }
        };
        let meta = || Meta {
            call: cx.call_id.clone(),
            command: a.command.clone(),
            label: self.label(&input),
            sandboxed: sandbox.is_some(),
            spill_dir: cx.spill_dir.clone(),
        };
        if let Some(table) = table {
            return background(&table, child, tree, meta(), sandbox, &limits, &cx.shell).await;
        }
        let out = Arc::new(Out::fore(cx.live.clone()));
        let readers = pump(&mut child, &out);
        // The user may move it to the background while it runs (the main agent's only).
        let mut movable = cx.procs.as_ref().map(|t| t.movable(&cx.call_id));
        enum End {
            Exited(std::process::ExitStatus),
            Timeout,
            Cancelled,
            Moved(Arc<Proc>),
        }
        let limit = tokio::time::sleep(timeout);
        tokio::pin!(limit);
        let end = loop {
            let asked = async {
                match movable.as_mut() {
                    Some(m) => m.asked().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                s = child.wait() => break End::Exited(s?),
                _ = &mut limit => break End::Timeout,
                _ = cx.cancel.cancelled() => break End::Cancelled,
                _ = asked => {
                    if let Some(t) = &cx.procs {
                        match t.reserve(meta()) {
                            Ok(p) => break End::Moved(p),
                            Err(e) => tracing::warn!("a command could not move to the background: {e}"),
                        }
                    }
                }
            }
        };
        drop(movable);
        if let (End::Moved(proc), Some(t)) = (&end, &cx.procs) {
            let shown = out.to_back(proc);
            t.run(proc, child, tree, readers);
            t.keep(proc);
            if let Some(c) = checkpoint {
                let changes = c.after().await;
                if !changes.is_empty() {
                    cx.state.lock().unwrap().changes.extend(changes);
                }
            }
            let mut text = if shown.trim().is_empty() {
                "(no output)".to_string()
            } else {
                shown.trim_end_matches('\n').to_string()
            };
            text.push_str(&format!(
                "\n[moved to the background as {} by the user]",
                proc.id
            ));
            return Ok(ToolOutput::ok(text).with_detail(format!("background · {}", proc.id)));
        }
        if matches!(end, End::Exited(_)) {
            tree.release();
        } else {
            tree.kill();
            let _ = child.kill().await;
        }
        for r in readers {
            let _ = tokio::time::timeout(Duration::from_secs(2), r).await;
        }
        if let Some(c) = checkpoint {
            let changes = c.after().await;
            if !changes.is_empty() {
                cx.state.lock().unwrap().changes.extend(changes);
            }
        }
        // Colours, cursor moves and progress redraws are for a terminal: the model reads
        // the text, and the apps show it as text.
        let text = plain(&out.take());
        let ended = match end {
            End::Exited(s) => Ended::Code(s.code()),
            End::Timeout => Ended::Timeout(timeout),
            End::Cancelled | End::Moved(_) => return Err(ToolError::Cancelled),
        };
        let mut notes: Vec<String> = net.as_ref().and_then(|n| n.note()).into_iter().collect();
        notes.extend(cx.shell.result_hint(&a.command, &text));
        result(text, ended, sandbox, &limits, &notes)
    }
}

/// How a command that is not in the background ended.
enum Ended {
    /// It exited: its code, `None` when a signal ended it.
    Code(Option<i32>),
    Timeout(Duration),
}

/// The call's result: the output, how it ended, `notes` (what the allowlist blocked,
/// the shell's hint), a sandbox hint.
fn result(
    mut text: String,
    ended: Ended,
    sandbox: Option<&Arc<crate::sandbox::Sandbox>>,
    limits: &Limits,
    notes: &[String],
) -> Result<ToolOutput, ToolError> {
    if text.len() >= MAX_CAPTURE {
        text.push_str("\n… output capture limit reached");
    }
    let code = match ended {
        Ended::Code(c) => c,
        Ended::Timeout(_) => None,
    };
    if let Some(s) = sandbox
        && s.wrapper_failed(&text, code)
    {
        s.fail(text.trim());
        return Err(ToolError::Failed(format!(
            "the sandbox did not start ({}); commands are not run until its check passes again (`low doctor`)",
            text.trim()
        )));
    }
    let hint = sandbox.and_then(|s| s.hint(&text, code));
    let lines = text.lines().count();
    let (suffix, detail, ok) = match ended {
        Ended::Code(Some(0)) => (String::new(), format!("exit 0 · {lines} lines"), true),
        Ended::Code(Some(c)) => (
            format!("\n[exit code {c}]"),
            format!("exit {c} · {lines} lines"),
            false,
        ),
        Ended::Code(None) => ("\n[terminated by a signal]".into(), "killed".into(), false),
        Ended::Timeout(t) => (
            format!(
                "\n[timed out after {}s; process killed]{}",
                t.as_secs(),
                longest(t, limits)
            ),
            "timed out".into(),
            false,
        ),
    };
    if text.trim().is_empty() {
        text = "(no output)".into();
    }
    text.push_str(&suffix);
    for n in notes {
        text.push('\n');
        text.push_str(n);
    }
    if !ok && let Some(h) = hint {
        text.push('\n');
        text.push_str(h);
    }
    let mut out = ToolOutput::ok(text).with_detail(detail);
    out.is_error = !ok && suffix.contains("timed out");
    Ok(out)
}

/// The limit is taught where it bites: a call that ran out of the longest time it may ask.
fn longest(t: Duration, limits: &Limits) -> String {
    let max = limits.max();
    if t < max {
        return String::new();
    }
    if BACKGROUND_OFFERED {
        format!(
            " The longest a command may run here is {} s; start long commands with background.",
            max.as_secs()
        )
    } else {
        format!(
            " The longest a command may run here is {} s.",
            max.as_secs()
        )
    }
}

/// `background`: the command joins the table and the call returns at once; one that ends
/// within [`AT_ONCE`] is a normal result instead.
async fn background(
    table: &Arc<ProcTable>,
    mut child: tokio::process::Child,
    mut tree: crate::proc::Tree,
    meta: Meta,
    sandbox: Option<&Arc<crate::sandbox::Sandbox>>,
    limits: &Limits,
    shell: &crate::shell::ShellSpec,
) -> Result<ToolOutput, ToolError> {
    let command = meta.command.clone();
    let proc = match table.reserve(meta) {
        Ok(p) => p,
        Err(e) => {
            tree.kill();
            let _ = child.kill().await;
            return Err(ToolError::Failed(e));
        }
    };
    let out = Arc::new(Out(Mutex::new(Mode::Back(proc.clone()))));
    let readers = pump(&mut child, &out);
    table.run(&proc, child, tree, readers);
    let at_once = tokio::time::timeout(AT_ONCE, proc.ended()).await.is_ok();
    if at_once || !table.announce(&proc) {
        let (text, code) = proc.output(MAX_CAPTURE as u64);
        table.discard(&proc);
        let notes: Vec<String> = shell.result_hint(&command, &text).into_iter().collect();
        let mut out = result(
            text.trim_end_matches('\n').to_string(),
            Ended::Code(code),
            sandbox,
            limits,
            &notes,
        )?;
        out.text
            .push_str("\n[ended at once; not kept in the background]");
        return Ok(out);
    }
    let pid = table
        .node(&proc.id)
        .and_then(|n| n.pid)
        .map_or_else(|| "?".to_string(), |p| p.to_string());
    Ok(ToolOutput::ok(format!(
        "Started in the background as {} (pid {pid}). Read its output with bash_output, stop it with bash_kill. It ends when this session closes.",
        proc.id
    ))
    .with_detail(format!("started · {}", proc.id)))
}

/// Where a running command's output goes: the call's result and the live view, or, once
/// it is in the background, its [`Proc`].
struct Out(Mutex<Mode>);

enum Mode {
    Fore {
        buf: String,
        live: Option<tokio::sync::mpsc::UnboundedSender<String>>,
    },
    Back(Arc<Proc>),
}

impl Out {
    fn fore(live: Option<tokio::sync::mpsc::UnboundedSender<String>>) -> Out {
        Out(Mutex::new(Mode::Fore {
            buf: String::new(),
            live,
        }))
    }

    /// Text stream `stream` printed, escape sequences taken out.
    fn push(&self, stream: usize, clean: &str) {
        match &mut *self.0.lock().unwrap() {
            Mode::Fore { buf, live } => {
                if let Some(l) = live {
                    let _ = l.send(clean.to_string());
                }
                if buf.len() < MAX_CAPTURE {
                    buf.push_str(clean);
                }
            }
            Mode::Back(p) => p.push(stream, clean),
        }
    }

    /// The foreground output so far.
    fn take(&self) -> String {
        match &mut *self.0.lock().unwrap() {
            Mode::Fore { buf, .. } => std::mem::take(buf),
            Mode::Back(_) => String::new(),
        }
    }

    /// From now on the output goes to `proc`; what was printed before goes there too, as
    /// read, and is returned for the call's result.
    fn to_back(&self, proc: &Arc<Proc>) -> String {
        let mut mode = self.0.lock().unwrap();
        let text = match std::mem::replace(&mut *mode, Mode::Back(proc.clone())) {
            Mode::Fore { buf, .. } => plain(&buf),
            Mode::Back(_) => String::new(),
        };
        proc.seed(&text);
        text
    }
}

/// Read a command's stdout and stderr into `out`, each as it comes: a character cut
/// between two reads waits for its rest, and escape sequences are taken out (one cut in
/// two waits too). The pumps end when the pipes close.
fn pump(child: &mut tokio::process::Child, out: &Arc<Out>) -> Vec<tokio::task::JoinHandle<()>> {
    let streams = [
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
    ];
    let mut readers = Vec::new();
    for (i, stream) in streams.into_iter().enumerate() {
        let Some(mut stream) = stream else { continue };
        let out = out.clone();
        readers.push(tokio::spawn(async move {
            let mut chunk = vec![0u8; 8192];
            let mut strip = Strip::default();
            let mut utf8 = crate::proc::Utf8Stream::default();
            loop {
                let (s, end) = match stream.read(&mut chunk).await {
                    Ok(0) | Err(_) => (utf8.finish(), true),
                    Ok(n) => (utf8.push(&chunk[..n]), false),
                };
                if !s.is_empty() {
                    let clean = strip.push(&s);
                    if !clean.is_empty() {
                        out.push(i, &clean);
                    }
                }
                if end {
                    break;
                }
            }
        }));
    }
    readers
}

/// Terminal escape sequences taken out of a stream, which may cut one in two: what is left
/// of an unfinished one waits for the next chunk.
#[derive(Default)]
struct Strip {
    held: String,
}

impl Strip {
    fn push(&mut self, chunk: &str) -> String {
        let mut s = std::mem::take(&mut self.held);
        s.push_str(chunk);
        let (out, rest) = strip_escapes(&s, true);
        self.held = rest;
        out
    }
}

/// Command output as text: escape sequences (CSI colours and cursor moves, OSC titles and
/// links, two-character escapes) and control characters other than newline and tab taken
/// out, `\r\n` as `\n`, and a line redrawn with `\r` (a progress bar) as its last state.
pub(crate) fn plain(raw: &str) -> String {
    let (text, _) = strip_escapes(raw, false);
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let line = line.trim_end_matches('\r');
        out.push_str(line.rsplit('\r').next().unwrap_or(line));
    }
    out
}

/// `s` without escape sequences, and (with `partial`) an unfinished one at its end.
fn strip_escapes(s: &str, partial: bool) -> (String, String) {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let rest = |from: usize| c[from..].iter().collect::<String>();
    while i < c.len() {
        let ch = c[i];
        if ch == '\x1b' || ch == '\u{9b}' {
            let start = i;
            let (kind, body) = if ch == '\u{9b}' {
                ('[', i + 1)
            } else {
                match c.get(i + 1) {
                    Some(&k) => (k, i + 2),
                    None if partial => return (out, rest(start)),
                    None => break,
                }
            };
            let end = match kind {
                // CSI: parameters and intermediates, then a final byte in @..~.
                '[' => c[body..]
                    .iter()
                    .position(|x| ('@'..='~').contains(x))
                    .map(|p| body + p + 1),
                // OSC, DCS, SOS, PM, APC: to BEL or ST (ESC backslash).
                ']' | 'P' | 'X' | '^' | '_' => (body..c.len()).find_map(|j| match c[j] {
                    '\x07' => Some(j + 1),
                    '\x1b' if c.get(j + 1) == Some(&'\\') => Some(j + 2),
                    _ => None,
                }),
                // ESC, intermediates, a final byte: `ESC ( B`, `ESC =`.
                _ => (i + 1..c.len())
                    .find(|&j| !(' '..='/').contains(&c[j]))
                    .map(|j| j + 1),
            };
            match end {
                Some(e) => i = e,
                None if partial => return (out, rest(start)),
                None => break,
            }
            continue;
        }
        if (ch < ' ' && !matches!(ch, '\n' | '\t' | '\r')) || ch == '\x7f' {
            i += 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    (out, String::new())
}

#[cfg(test)]
mod strip_tests {
    use super::*;

    #[test]
    fn escapes_are_taken_out_and_redrawn_lines_keep_their_last_state() {
        assert_eq!(
            plain("\x1b[1;31merror\x1b[0m: bad\r\n\x1b]0;title\x07ok\n"),
            "error: bad\nok\n"
        );
        assert_eq!(
            plain("\x1b]8;;https://x.dev\x1b\\link\x1b]8;;\x1b\\ \x1b(Bdone\x08"),
            "link done"
        );
        assert_eq!(plain("  10%\r  50%\r 100%\ncompiled"), " 100%\ncompiled");
        assert_eq!(plain("tab\there\x07"), "tab\there");
        assert_eq!(plain("cut \x1b[3"), "cut ");
    }

    #[test]
    fn a_sequence_cut_between_chunks_is_held_for_the_next() {
        let mut s = Strip::default();
        assert_eq!(s.push("a\x1b"), "a");
        assert_eq!(s.push("[3"), "");
        assert_eq!(s.push("2mgreen\x1b[0m b"), "green b");
        assert_eq!(s.push("\x1b]0;t"), "");
        assert_eq!(s.push("itle\x07c"), "c");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::tools::testutil::{cx, tempdir};

    #[test]
    fn a_command_is_labelled_by_its_description() {
        let full = Bash.spec(Profile::Full).input_schema;
        assert!(
            full["properties"]["description"]["description"]
                .as_str()
                .unwrap()
                .starts_with("What this command does, 5 to 10 words")
        );
        assert_eq!(
            full["required"],
            json!(["command"]),
            "the label is optional"
        );
        let lean = Bash.spec(Profile::Lean).input_schema;
        assert!(lean["properties"].get("description").is_none());
        let call =
            json!({"command": "cargo test -p parser", "description": "  Run the\nparser tests "});
        assert_eq!(Bash.label(&call).as_deref(), Some("Run the parser tests"));
        assert_eq!(
            Bash.label(&json!({"command": "ls", "description": " "})),
            None
        );
        assert_eq!(Bash.label(&json!({"command": "ls"})), None);
        let long = "word ".repeat(40);
        let cut = Bash
            .label(&json!({"command": "ls", "description": long}))
            .unwrap();
        assert!(cut.ends_with("word…") && cut.chars().count() <= 80, "{cut}");
    }

    #[tokio::test]
    async fn runs_commands_reports_exit_codes_and_scrubs_secrets() {
        let d = tempdir("bash");
        let c = cx(&d);
        let ok = Bash
            .run(json!({"command": "echo hi && echo err >&2"}), &c)
            .await
            .unwrap();
        assert!(ok.text.contains("hi") && ok.text.contains("err"));
        assert!(ok.detail.unwrap().starts_with("exit 0"));
        let fail = Bash.run(json!({"command": "exit 3"}), &c).await.unwrap();
        assert!(fail.text.contains("[exit code 3]"));
        unsafe { std::env::set_var("LOW_TEST_API_KEY", "sk-secret") };
        let env = Bash
            .run(
                json!({"command": "echo \"key=${LOW_TEST_API_KEY:-none}\""}),
                &c,
            )
            .await
            .unwrap();
        assert!(env.text.contains("key=none"), "{}", env.text);
    }

    #[tokio::test]
    async fn colours_are_not_in_the_result() {
        let d = tempdir("bash-ansi");
        let out = Bash
            .run(
                json!({"command": "printf '\\033[32mok\\033[0m\\n50%%\\r100%%\\n'"}),
                &cx(&d),
            )
            .await
            .unwrap();
        assert_eq!(out.text, "ok\n100%\n");
    }

    #[tokio::test]
    async fn timeouts_kill_the_process() {
        let d = tempdir("bash-timeout");
        let out = Bash
            .run(json!({"command": "sleep 30", "timeout_ms": 1000}), &cx(&d))
            .await
            .unwrap();
        assert!(out.text.contains("timed out after 1s"));
    }

    #[tokio::test]
    async fn a_timeout_stops_what_the_command_started() {
        let d = tempdir("bash-tree");
        let beat = d.join("beat");
        let out = Bash
            .run(
                json!({
                    "command": "(while :; do echo . >> beat; sleep 0.1; done) & wait",
                    "timeout_ms": 1000
                }),
                &cx(&d),
            )
            .await
            .unwrap();
        assert!(out.text.contains("timed out after 1s"), "{}", out.text);
        let size = || std::fs::metadata(&beat).map(|m| m.len()).unwrap_or(0);
        assert!(size() > 0, "the grandchild never beat");
        tokio::time::sleep(Duration::from_millis(300)).await;
        let a = size();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(size(), a, "a grandchild outlived the timeout");
    }

    /// A command the classifier calls read-only is not scanned around (no manifest is
    /// written); one that may write is, and its changes join the list.
    #[tokio::test]
    async fn a_read_only_command_skips_the_checkpoint() {
        let d = tempdir("bash-cp");
        let project = d.join("project");
        let session = d.join("state").join("sessions").join("p").join("s1");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&session).unwrap();
        std::fs::write(project.join("a.txt"), "a\n").unwrap();
        let c = ToolCx {
            checkpoint: Some(Arc::new(crate::checkpoint::Checkpoints::new(
                &project,
                &session,
                &crate::config::RewindConfig::default(),
            ))),
            ..cx(&project)
        };
        let out = Bash.run(json!({"command": "cat a.txt"}), &c).await.unwrap();
        assert_eq!(out.text.trim_end(), "a");
        assert!(
            !session.join("manifest.json").exists(),
            "a read-only command was scanned"
        );
        Bash.run(json!({"command": "printf b > b.txt"}), &c)
            .await
            .unwrap();
        let changed: Vec<PathBuf> = c
            .state
            .lock()
            .unwrap()
            .changes
            .iter()
            .map(|f| f.path.clone())
            .collect();
        assert!(changed.iter().any(|p| p.ends_with("b.txt")), "{changed:?}");
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use crate::tools::testutil::{cx, tempdir};

    #[tokio::test]
    async fn cmd_runs_the_command_as_written_and_reports_its_exit_code() {
        let d = tempdir("bash-cmd");
        let out = Bash
            .run(json!({"command": "echo \"a  b\" & exit 3"}), &cx(&d))
            .await
            .unwrap();
        assert!(out.text.contains("\"a  b\""), "{}", out.text);
        assert!(out.text.contains("[exit code 3]"), "{}", out.text);
    }
}
