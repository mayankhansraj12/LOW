//! `bash`: run a shell command (non-interactive, own process group, scrubbed environment)
//! in the session's shell ([`crate::shell::ShellSpec`]).

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, parse_input, resolve, str_field};
use async_trait::async_trait;
use low_types::{PreviewKind, ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncReadExt;

const DEFAULT_TIMEOUT_MS: u64 = 120_000;
const MAX_TIMEOUT_MS: u64 = 600_000;
const MAX_CAPTURE: usize = 8 * 1024 * 1024;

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
            Profile::Lean => {
                "Run a shell command in the working directory and return its output. Non-interactive. Do not search the whole disk; use grep/glob."
            }
            Profile::Full => {
                "Run a shell command (bash on macOS/Linux, cmd on Windows) in the working directory and \
                 return combined stdout/stderr and the exit code. Commands are non-interactive (no stdin), each \
                 call is a fresh shell, the default timeout is 120 s (max 600 s). Prefer the read/grep/glob tools \
                 for looking at files; never scan the whole filesystem."
            }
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
        let timeout = Duration::from_millis(
            a.timeout_ms
                .unwrap_or(DEFAULT_TIMEOUT_MS)
                .clamp(1000, MAX_TIMEOUT_MS),
        );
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
        // What the command changes in the project, so a rewind undoes it (lane F5).
        let checkpoint = match &cx.checkpoint {
            Some(c) => c.before(&cx.call_id).await,
            None => None,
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
        let buf = Arc::new(Mutex::new(String::new()));
        let mut readers = Vec::new();
        for stream in [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let buf = buf.clone();
            let live = cx.live.clone();
            readers.push(tokio::spawn(async move {
                let mut stream = stream;
                let mut chunk = vec![0u8; 8192];
                let mut shown = Strip::default();
                // A character cut between two reads waits for its rest.
                let mut utf8 = crate::proc::Utf8Stream::default();
                loop {
                    let (s, end) = match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => (utf8.finish(), true),
                        Ok(n) => (utf8.push(&chunk[..n]), false),
                    };
                    if !s.is_empty() {
                        if let Some(l) = &live {
                            let clean = shown.push(&s);
                            if !clean.is_empty() {
                                let _ = l.send(clean);
                            }
                        }
                        let mut b = buf.lock().unwrap();
                        if b.len() < MAX_CAPTURE {
                            b.push_str(&s);
                        }
                    }
                    if end {
                        break;
                    }
                }
            }));
        }
        enum End {
            Exited(std::process::ExitStatus),
            Timeout,
            Cancelled,
        }
        let end = tokio::select! {
            s = child.wait() => End::Exited(s?),
            _ = tokio::time::sleep(timeout) => End::Timeout,
            _ = cx.cancel.cancelled() => End::Cancelled,
        };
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
        let mut text = plain(&std::mem::take(&mut *buf.lock().unwrap()));
        if text.len() >= MAX_CAPTURE {
            text.push_str("\n… output capture limit reached");
        }
        let code = match &end {
            End::Exited(s) => s.code(),
            _ => None,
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
        let (suffix, detail, ok) = match end {
            End::Exited(s) => match s.code() {
                Some(0) => (String::new(), format!("exit 0 · {lines} lines"), true),
                Some(c) => (
                    format!("\n[exit code {c}]"),
                    format!("exit {c} · {lines} lines"),
                    false,
                ),
                None => ("\n[terminated by a signal]".into(), "killed".into(), false),
            },
            End::Timeout => (
                format!("\n[timed out after {}s; process killed]", timeout.as_secs()),
                "timed out".into(),
                false,
            ),
            End::Cancelled => return Err(ToolError::Cancelled),
        };
        if text.trim().is_empty() {
            text = "(no output)".into();
        }
        text.push_str(&suffix);
        if !ok && let Some(h) = hint {
            text.push('\n');
            text.push_str(h);
        }
        let mut out = ToolOutput::ok(text).with_detail(detail);
        out.is_error = !ok && suffix.contains("timed out");
        Ok(out)
    }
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
