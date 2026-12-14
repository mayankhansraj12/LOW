//! The shell commands run in (plan-windows-shell 2.1): one per session, resolved when the
//! engine starts and again when an epoch starts, held as `Arc<ShellSpec>` and used by both
//! the prompt's environment note and `bash`, so the two never disagree. Sub-agents get
//! their parent's.
//!
//! macOS and Linux run `/bin/bash`, else `/bin/sh`. Windows runs what `[shell] windows`
//! says: by default the first found of Git Bash, PowerShell 7 and Windows PowerShell 5.1,
//! and cmd only when chosen or when none is there ([`detect`]). How each is started is in
//! [`invoke`].

pub mod detect;
pub mod invoke;

use crate::config::ShellConfig;
use crate::permissions::Dialect;
use low_types::{ShellChoice, ShellInfo, ShellKind};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Whether the environment note carries the sentence that says how the shell's commands
/// are written ([`ShellSpec::note`]). Off until lane FLIP changes the prompt once for
/// everything in plan-windows-shell, so a request's prefix stays as it is.
pub const SHELL_NOTE_LIVE: bool = false;

/// A resolved shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellSpec {
    pub kind: ShellKind,
    /// The program, as LOW starts it.
    pub program: PathBuf,
    /// The shell `[shell] windows` chose when it was not found (another runs instead).
    pub missing: Option<ShellChoice>,
    /// LOW's cache folder: long scripts and PowerShell's module cache go under it.
    cache: Option<PathBuf>,
}

impl Default for ShellSpec {
    /// This computer's shell with `[shell]` as it is by default.
    fn default() -> Self {
        Self::resolve(&ShellConfig::default())
    }
}

impl ShellSpec {
    /// `kind` started as `program`.
    pub fn new(kind: ShellKind, program: impl Into<PathBuf>) -> ShellSpec {
        ShellSpec {
            kind,
            program: program.into(),
            missing: None,
            cache: None,
        }
    }

    /// With `dir` as LOW's cache folder (long scripts, PowerShell's module cache).
    pub fn with_cache(mut self, dir: impl Into<PathBuf>) -> ShellSpec {
        self.cache = Some(dir.into());
        self
    }

    /// The shell for `[shell]` on this computer. Reads no process output: it only looks
    /// for files.
    pub fn resolve(cfg: &ShellConfig) -> ShellSpec {
        Self::resolve_in(cfg, &detect::System)
    }

    /// The shell for `[shell]` on `env`'s computer ([`detect::FakeEnv`] in tests).
    pub fn resolve_in(cfg: &ShellConfig, env: &dyn detect::Env) -> ShellSpec {
        let found = detect::resolve(cfg, env);
        if let Some(m) = found.missing {
            tracing::warn!(
                "[shell] windows = {m:?} was not found; commands run in {}",
                found.kind.name()
            );
        }
        ShellSpec {
            kind: found.kind,
            program: found.program,
            missing: found.missing,
            cache: env.cache_dir(),
        }
    }

    /// The name block B's environment line gives it (`bash`, `sh`, `Git Bash`,
    /// `PowerShell 7`, `Windows PowerShell 5.1`, `cmd`).
    pub fn name(&self) -> &'static str {
        self.kind.name()
    }

    /// The fixed sentence that follows the name on Windows ([`ShellSpec::note_text`]);
    /// empty while [`SHELL_NOTE_LIVE`] is off.
    pub fn note(&self) -> &'static str {
        if SHELL_NOTE_LIVE {
            self.note_text()
        } else {
            ""
        }
    }

    /// The sentence that tells the model how this shell's commands are written; empty for
    /// bash and sh on macOS and Linux.
    pub fn note_text(&self) -> &'static str {
        match self.kind {
            ShellKind::Bash | ShellKind::Sh => "",
            ShellKind::GitBash => {
                "Commands run in Git Bash on Windows: POSIX commands work, and Windows programs take C:\\ paths."
            }
            ShellKind::Pwsh => {
                "Commands run in PowerShell 7: use PowerShell syntax; && and || work."
            }
            ShellKind::Powershell => {
                "Commands run in Windows PowerShell 5.1: use PowerShell syntax; there is no &&, so join with ; and if ($?) { … }. Write files with the write tool, not > or Set-Content."
            }
            ShellKind::Cmd => {
                "Commands run in cmd.exe: use cmd syntax (dir, type, findstr); & and && join commands."
            }
        }
    }

    /// What a resumed session tells the model once when its commands ran in `before` (a
    /// name from the log, [`ShellSpec::name`]) and now run in this shell; `None` when it is
    /// the same.
    pub fn change_reminder(&self, before: &str) -> Option<String> {
        (before != self.name()).then(|| {
            format!(
                "Commands now run in {}; earlier in this conversation they ran in {before}.",
                self.name()
            )
        })
    }

    /// The line a command's result ends with when PowerShell's execution policy stopped a
    /// script (`npm` is `npm.ps1` first on PATH): the `.cmd` beside it runs the same
    /// thing. LOW leaves the policy as the user set it.
    pub fn result_hint(&self, command: &str, output: &str) -> Option<String> {
        if !matches!(self.kind, ShellKind::Pwsh | ShellKind::Powershell)
            || !output.contains("running scripts is disabled on this system")
        {
            return None;
        }
        // "File C:\…\npm.ps1 cannot be loaded because running scripts is disabled …"
        let script = output
            .split_whitespace()
            .find(|w| w.to_ascii_lowercase().ends_with(".ps1"))?;
        let stem = script.rsplit(['\\', '/']).next()?;
        let stem = &stem[..stem.len() - 4];
        let trimmed = command.trim_start();
        let first = trimmed.split_whitespace().next().unwrap_or("");
        let instead = if first.eq_ignore_ascii_case(stem) {
            format!("{stem}.cmd{}", &trimmed[first.len()..])
        } else {
            format!("{stem}.cmd")
        };
        Some(format!(
            "[shell] PowerShell's execution policy stopped a script. \"{}\" runs the same thing.",
            instead.trim_end()
        ))
    }

    /// The classifier's dialect for this shell's command lines.
    pub fn dialect(&self) -> Dialect {
        match self.kind {
            ShellKind::Bash | ShellKind::Sh | ShellKind::GitBash => Dialect::Posix,
            ShellKind::Cmd => Dialect::Cmd,
            ShellKind::Pwsh | ShellKind::Powershell => Dialect::PowerShell,
        }
    }

    /// How `command` is run in this shell ([`invoke`]).
    pub fn command_line(&self, command: &str) -> CommandLine {
        invoke::command_line(self, command)
    }

    /// What `low doctor` and Settings show (no version: [`ShellSpec::version`] asks).
    pub fn info(&self) -> ShellInfo {
        ShellInfo {
            kind: self.kind,
            path: self.program.display().to_string(),
            version: None,
        }
    }

    /// The shell's version, asked of it (`5.2.37`, `7.4.6`, Git's `2.47.1` for Git Bash);
    /// `None` when it does not answer within five seconds. Runs a program: for `low
    /// doctor`, not a session.
    pub fn version(&self) -> Option<String> {
        let out = |program: &Path, args: &[&str]| -> Option<String> {
            let mut c = std::process::Command::new(program);
            c.args(args)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
            }
            let child = c.spawn().ok()?;
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(child.wait_with_output());
            });
            let o = rx.recv_timeout(Duration::from_secs(5)).ok()?.ok()?;
            Some(String::from_utf8_lossy(&o.stdout).into_owned())
        };
        let number = |s: &str| -> Option<String> {
            let v: String = s
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            let v = v.trim_end_matches('.');
            (!v.is_empty()).then(|| v.to_string())
        };
        match self.kind {
            ShellKind::Bash | ShellKind::Sh | ShellKind::GitBash => {
                if self.kind == ShellKind::GitBash {
                    // Git's version: `git version 2.47.1.windows.1` from `bin\git.exe`.
                    let git = self.program.with_file_name("git.exe");
                    if let Some(v) = out(&git, &["--version"])
                        .as_deref()
                        .and_then(|s| s.split_whitespace().nth(2))
                    {
                        let v = v.split(".windows").next().unwrap_or(v);
                        return Some(v.to_string());
                    }
                }
                // `GNU bash, version 5.2.37(1)-release (…)`
                let s = out(&self.program, &["--version"])?;
                let first = s.lines().next()?;
                number(first.split("version").nth(1)?)
            }
            ShellKind::Pwsh | ShellKind::Powershell => {
                let s = out(
                    &self.program,
                    &[
                        "-NoLogo",
                        "-NoProfile",
                        "-NonInteractive",
                        "-Command",
                        "$PSVersionTable.PSVersion.ToString()",
                    ],
                )?;
                number(s.trim())
            }
            // `Microsoft Windows [Version 10.0.22631.4602]`
            ShellKind::Cmd => {
                let s = out(&self.program, &["/D", "/C", "ver"])?;
                number(s.split("Version").nth(1)?)
            }
        }
    }
}

/// How a command line's arguments are read back on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quote {
    /// As the Microsoft C runtime splits them (PowerShell; Rust's own quoting).
    Msvc,
    /// As the MSYS runtime does (Git Bash).
    Msys,
    /// The flags, then the text in one pair of quotes, which `cmd /S` takes off.
    Cmd,
}

/// A command as a shell runs it: the program, its arguments (the last holds the command,
/// or what runs it), and the environment it needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    program: OsString,
    args: Vec<String>,
    /// The command as written.
    command: String,
    quote: Quote,
    env: Vec<(OsString, OsString)>,
}

impl CommandLine {
    pub fn program(&self) -> &OsStr {
        &self.program
    }

    /// The arguments, each one as the shell gets it, for a wrapper that starts the shell
    /// itself (the sandbox on macOS and Linux).
    pub fn args(&self) -> Vec<&OsStr> {
        self.args.iter().map(OsStr::new).collect()
    }

    /// The arguments as one Windows command line after the program, quoted the way this
    /// shell reads them back, for a wrapper that starts it with its own `CreateProcess`.
    pub fn windows_args(&self) -> String {
        invoke::windows_args(&self.args, self.quote)
    }

    /// Variables the shell needs set (PowerShell's module cache).
    pub fn env(&self) -> &[(OsString, OsString)] {
        &self.env
    }

    /// The command text.
    pub fn text(&self) -> &str {
        &self.command
    }

    /// The command to run directly in `dir`. Start it with [`crate::proc::spawn`].
    pub fn command(&self, dir: &Path) -> tokio::process::Command {
        let mut c = tokio::process::Command::new(&self.program);
        c.current_dir(dir);
        for (k, v) in &self.env {
            c.env(k, v);
        }
        #[cfg(windows)]
        c.raw_arg(self.windows_args());
        #[cfg(not(windows))]
        c.args(&self.args);
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_is_bash_or_sh_off_windows_and_found_on_it() {
        let s = ShellSpec::default();
        let line = s.command_line("echo hi");
        let args: Vec<String> = line
            .args()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        if cfg!(windows) {
            assert!(!matches!(s.kind, ShellKind::Bash | ShellKind::Sh));
        } else {
            assert!(matches!(s.kind, ShellKind::Bash | ShellKind::Sh));
            assert_eq!(args, ["-c", "echo hi"]);
            assert_eq!(s.dialect(), Dialect::Posix);
        }
        assert_eq!(line.text(), "echo hi");
        assert_eq!(s.note(), "");
        assert_eq!(s.info().path, s.program.display().to_string());
    }
}
