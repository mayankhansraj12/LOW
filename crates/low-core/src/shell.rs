//! The shell commands run in (plan-windows-shell 2.1): one per session, resolved when the
//! engine starts and again when an epoch starts, held as `Arc<ShellSpec>` and used by both
//! the prompt's environment note and `bash`, so the two never disagree. Sub-agents get
//! their parent's.
//!
//! macOS and Linux run `/bin/bash`, else `/bin/sh`. Windows runs `cmd` for now; lane A2a
//! adds `[shell] windows` (Git Bash, PowerShell 7, Windows PowerShell 5.1) here and in
//! `shell/{detect,invoke}.rs`.

use crate::config::ShellConfig;
use crate::permissions::Dialect;
use low_types::{ShellInfo, ShellKind};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// A resolved shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellSpec {
    pub kind: ShellKind,
    /// The program, as LOW starts it.
    pub program: PathBuf,
}

impl Default for ShellSpec {
    /// This computer's shell with `[shell]` as it is by default.
    fn default() -> Self {
        Self::resolve(&ShellConfig::default())
    }
}

impl ShellSpec {
    /// The shell for `[shell]` on this computer. Reads no process output: it only looks
    /// for files.
    pub fn resolve(_cfg: &ShellConfig) -> ShellSpec {
        if cfg!(windows) {
            ShellSpec {
                kind: ShellKind::Cmd,
                program: PathBuf::from("cmd"),
            }
        } else if Path::new("/bin/bash").exists() {
            ShellSpec {
                kind: ShellKind::Bash,
                program: PathBuf::from("/bin/bash"),
            }
        } else {
            ShellSpec {
                kind: ShellKind::Sh,
                program: PathBuf::from("/bin/sh"),
            }
        }
    }

    /// The name block B's environment line gives it (`bash`, `sh`, `cmd`).
    pub fn name(&self) -> &'static str {
        self.kind.name()
    }

    /// The fixed sentence that follows the name on Windows ("Commands run in Git Bash on
    /// Windows: …"); empty until lane FLIP changes the prompt.
    pub fn note(&self) -> &'static str {
        ""
    }

    /// The classifier's dialect for this shell's command lines.
    pub fn dialect(&self) -> Dialect {
        match self.kind {
            ShellKind::Bash | ShellKind::Sh | ShellKind::GitBash => Dialect::Posix,
            ShellKind::Cmd => Dialect::Cmd,
            ShellKind::Pwsh | ShellKind::Powershell => Dialect::PowerShell,
        }
    }

    /// The shell's flags before the command.
    fn flags(&self) -> &'static [&'static str] {
        match self.kind {
            ShellKind::Cmd => crate::proc::CMD_FLAGS,
            _ => &["-c"],
        }
    }

    /// How `command` is run in this shell.
    pub fn command_line(&self, command: &str) -> CommandLine {
        CommandLine {
            program: self.program.clone().into_os_string(),
            flags: self.flags().iter().map(OsString::from).collect(),
            command: command.to_string(),
        }
    }

    /// What `low doctor` and Settings show.
    pub fn info(&self) -> ShellInfo {
        ShellInfo {
            kind: self.kind,
            path: self.program.display().to_string(),
            version: None,
        }
    }
}

/// A command as a shell runs it: the program, its flags, then the command text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    program: OsString,
    flags: Vec<OsString>,
    command: String,
}

impl CommandLine {
    pub fn program(&self) -> &OsStr {
        &self.program
    }

    /// The flags and the command, each one argument, for a wrapper that starts the shell
    /// itself (the sandbox).
    pub fn args(&self) -> Vec<&OsStr> {
        self.flags
            .iter()
            .map(OsString::as_os_str)
            .chain([OsStr::new(&self.command)])
            .collect()
    }

    /// The command text.
    pub fn text(&self) -> &str {
        &self.command
    }

    /// The command to run directly in `dir`. On Windows the text goes as it is
    /// ([`crate::proc::shell_arg`]).
    pub fn command(&self, dir: &Path) -> tokio::process::Command {
        let mut c = tokio::process::Command::new(&self.program);
        c.args(&self.flags).current_dir(dir);
        crate::proc::shell_arg(&mut c, &self.command);
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_is_bash_or_sh_off_windows_and_cmd_on_it() {
        let s = ShellSpec::default();
        let line = s.command_line("echo hi");
        let args: Vec<String> = line
            .args()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        if cfg!(windows) {
            assert_eq!((s.kind, s.name()), (ShellKind::Cmd, "cmd"));
            assert_eq!(args, ["/D", "/S", "/C", "echo hi"]);
            assert_eq!(s.dialect(), Dialect::Cmd);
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
