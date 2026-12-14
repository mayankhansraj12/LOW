//! The shell family a command line is written in, which decides how the classifier reads
//! it (plan-windows-shell 2.1). A parameter, not `cfg!(windows)`, so every table and parser
//! is tested on every OS.

/// How a command line is read: chosen by the session's shell
/// ([`crate::shell::ShellSpec::dialect`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dialect {
    /// bash, sh and Git Bash.
    #[default]
    Posix,
    /// cmd.exe.
    Cmd,
    /// PowerShell 7 and Windows PowerShell 5.1.
    PowerShell,
}
