//! `bash`: run a shell command (non-interactive, own process group, scrubbed environment).

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, parse_input, resolve, str_field};
use async_trait::async_trait;
use low_types::{PreviewKind, ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::OsStr;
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

fn shell() -> (String, &'static str) {
    if cfg!(windows) {
        ("cmd".into(), "/C")
    } else if Path::new("/bin/bash").exists() {
        ("/bin/bash".into(), "-c")
    } else {
        ("/bin/sh".into(), "-c")
    }
}

#[cfg(unix)]
fn kill_group(pid: u32) {
    unsafe {
        libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
    }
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
        let (sh, flag) = shell();
        // An approved `outside_sandbox` runs as v0.1 did (the permission check asked).
        let sandbox = cx.sandbox.as_ref().filter(|_| !a.outside_sandbox);
        let mut cmd = match sandbox {
            Some(s) => {
                s.ready().await.map_err(ToolError::Failed)?;
                let args = [OsStr::new(flag), OsStr::new(&a.command)];
                s.command(OsStr::new(&sh), &args, &dir)
                    .map_err(|e| ToolError::Failed(e.to_string()))?
            }
            None => {
                let mut c = tokio::process::Command::new(&sh);
                c.arg(flag).arg(&a.command).current_dir(&dir);
                c
            }
        };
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
            .env("NO_COLOR", "1")
            .env("LOW_AGENT", "1")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if let Some(s) = sandbox {
                    // The wrapper itself did not start: never retry unsandboxed.
                    s.fail(&format!("the wrapper did not start ({e})"));
                    return Err(ToolError::Failed(format!(
                        "the sandbox did not start: {e}; commands are not run until its check passes again (`low doctor`)"
                    )));
                }
                return Err(ToolError::Failed(format!("cannot start shell: {e}")));
            }
        };
        let pid = child.id();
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
                loop {
                    match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let s = String::from_utf8_lossy(&chunk[..n]).into_owned();
                            if let Some(l) = &live {
                                let _ = l.send(s.clone());
                            }
                            let mut b = buf.lock().unwrap();
                            if b.len() < MAX_CAPTURE {
                                b.push_str(&s);
                            }
                        }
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
        if !matches!(end, End::Exited(_)) {
            #[cfg(unix)]
            if let Some(pid) = pid {
                kill_group(pid);
            }
            let _ = child.kill().await;
        }
        for r in readers {
            let _ = tokio::time::timeout(Duration::from_secs(2), r).await;
        }
        let mut text = std::mem::take(&mut *buf.lock().unwrap());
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::tools::testutil::{cx, tempdir};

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
    async fn timeouts_kill_the_process() {
        let d = tempdir("bash-timeout");
        let out = Bash
            .run(json!({"command": "sleep 30", "timeout_ms": 1000}), &cx(&d))
            .await
            .unwrap();
        assert!(out.text.contains("timed out after 1s"));
    }
}
