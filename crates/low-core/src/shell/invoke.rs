//! How each shell is started (plan-windows-shell 2.1).
//!
//! | Shell | Arguments after the program |
//! |---|---|
//! | bash, sh (macOS, Linux) | `-c <command>` |
//! | Git Bash | `--noprofile --norc -c <command>`, quoted the way the MSYS runtime reads it |
//! | PowerShell 7, Windows PowerShell 5.1 | `-NoLogo -NoProfile -NonInteractive -OutputFormat Text -Command <script>`, the command inside [`powershell_script`] |
//! | cmd | `/D /S /C "chcp 65001 >NUL & <command>"`, the text as it is |
//!
//! A command too long for a Windows command line (32,767 characters; cmd's own limit is
//! 8,191) goes to a file in LOW's cache folder, which the shell is told to run, and which
//! is gone once it is read (Git Bash, PowerShell) or after a day (cmd). A multi-line cmd
//! command goes to a file too: `cmd /C` stops at the first line. No `-EncodedCommand`:
//! antivirus rules flag it, and it halves the length.

use super::{CommandLine, Quote, ShellSpec};
use low_types::ShellKind;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Git Bash's flags before `-c`: no profile or rc file, so a command runs the same on
/// every computer.
pub const GIT_BASH_FLAGS: &[&str] = &["--noprofile", "--norc", "-c"];

/// Both PowerShells' flags before the script.
pub const POWERSHELL_FLAGS: &[&str] = &[
    "-NoLogo",
    "-NoProfile",
    "-NonInteractive",
    "-OutputFormat",
    "Text",
    "-Command",
];

/// What both PowerShells run before the command: UTF-8 out (no BOM), to the pipe and to
/// the programs it starts, no progress bars, and how many errors there were before it.
pub const POWERSHELL_PRELUDE: &str = "$ProgressPreference = 'SilentlyContinue'\n\
try { [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}\n\
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n\
$LowErrors = $Error.Count\n";

/// What both PowerShells run after the command: 0 when its last statement succeeded and
/// no statement wrote an error; else the exit code of the last program that set one; else
/// one. A cmdlet's error that does not stop the script (`Get-Item C:\no-such-path`) leaves
/// `$LASTEXITCODE` unset and `$?` true after a later statement, but it is in `$Error`;
/// `exit N` in the command ends it before this. (`powershell -Command` alone ends with 1
/// for any failure, and drops a program's own code.)
pub const POWERSHELL_SUFFIX: &str = "\nif ($? -and $Error.Count -le $LowErrors) { exit 0 }\n\
if ($LASTEXITCODE) { exit $LASTEXITCODE }\n\
exit 1\n";

/// The longest command line (in UTF-16 units) LOW passes to Git Bash or PowerShell;
/// Windows allows 32,767 with the program.
pub const LONG: usize = 30_000;

/// The longest command LOW passes to cmd on its command line (cmd allows 8,191).
pub const CMD_LONG: usize = 8_000;

/// A script file left behind (LOW ended before the shell read it, or a cmd file) is
/// removed after this long.
const STALE: Duration = Duration::from_secs(24 * 3600);

/// The command, wrapped as both PowerShells run it.
pub fn powershell_script(command: &str) -> String {
    format!("{POWERSHELL_PRELUDE}{command}{POWERSHELL_SUFFIX}")
}

/// How `command` runs in `spec`'s shell.
pub(super) fn command_line(spec: &ShellSpec, command: &str) -> CommandLine {
    let mut line = CommandLine {
        program: spec.program.clone().into_os_string(),
        args: Vec::new(),
        command: command.to_string(),
        quote: Quote::Msvc,
        env: Vec::new(),
    };
    let flags = |f: &[&str]| f.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    match spec.kind {
        ShellKind::Bash | ShellKind::Sh => {
            line.args = vec!["-c".into(), command.into()];
        }
        ShellKind::GitBash => {
            line.quote = Quote::Msys;
            line.args = flags(GIT_BASH_FLAGS);
            line.args.push(command.into());
            if too_long(&line)
                && let Some(file) = script_file(spec, "sh", command.as_bytes())
            {
                // Read, removed, then run in this shell: `$0` is the file.
                line.args = flags(GIT_BASH_FLAGS);
                line.args
                    .push(r#"eval "$(cat -- "$0"; rm -f -- "$0")""#.into());
                line.args.push(slashes(&file));
            }
        }
        ShellKind::Pwsh | ShellKind::Powershell => {
            line.args = flags(POWERSHELL_FLAGS);
            let script = powershell_script(command);
            line.args.push(script.clone());
            if too_long(&line)
                && let Some(file) = script_file(spec, "ps1", script.as_bytes())
            {
                // `-File` would meet the execution policy (Restricted by default on
                // Windows PowerShell); a script block made from the text does not.
                let p = file.display().to_string().replace('\'', "''");
                line.args = flags(POWERSHELL_FLAGS);
                line.args.push(format!(
                    "$p = '{p}'; $s = [System.IO.File]::ReadAllText($p); \
                     Remove-Item -LiteralPath $p -Force -ErrorAction SilentlyContinue; \
                     & ([scriptblock]::Create($s))"
                ));
            }
            if let Some(cache) = &spec.cache {
                let dir = cache.join("powershell");
                let _ = std::fs::create_dir_all(&dir);
                line.env.push((
                    OsString::from("PSModuleAnalysisCachePath"),
                    dir.join("ModuleAnalysisCache").into_os_string(),
                ));
            }
        }
        ShellKind::Cmd => {
            line.quote = Quote::Cmd;
            line.args = flags(crate::proc::CMD_FLAGS);
            let multi = command.contains(['\n', '\r']);
            let file = (multi || command.chars().count() > CMD_LONG)
                .then(|| {
                    // A batch file reads each line in the code page of the moment: after
                    // the `chcp` line, UTF-8.
                    let body = command.replace("\r\n", "\n").replace('\n', "\r\n");
                    let text = format!("@echo off\r\nchcp 65001 >NUL\r\n{body}\r\n");
                    script_file(spec, "cmd", text.as_bytes())
                })
                .flatten();
            line.args.push(match file {
                Some(f) => format!("\"{}\"", f.display()),
                None => format!("chcp 65001 >NUL & {command}"),
            });
        }
    }
    line
}

/// The arguments as one Windows command line (after the program), quoted for how
/// `quote` says the shell reads it.
pub(super) fn windows_args(args: &[String], quote: Quote) -> String {
    let mut out = String::new();
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        match quote {
            // The last is the text `cmd /S` takes as it is, inside one pair of quotes.
            Quote::Cmd if i + 1 == args.len() => {
                out.push('"');
                out.push_str(a);
                out.push('"');
            }
            Quote::Msys => msys_quote(a, &mut out),
            _ => msvc_quote(a, &mut out),
        }
    }
    out
}

/// `arg` as the Microsoft C runtime (and so PowerShell) splits a command line back into
/// arguments: in quotes when it has a space, a tab, a new line or a quote; a quote as
/// `\"`, and the backslashes before a quote (or the closing one) doubled.
pub fn msvc_quote(arg: &str, out: &mut String) {
    let quote = arg.is_empty() || arg.contains([' ', '\t', '\n', '\r', '"']);
    if !quote {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
}

/// `arg` as the MSYS runtime (Git Bash) reads a command line from a program that is not
/// its own. It globs and unquotes each word itself, so anything but a plain word goes in
/// double quotes, with `\` and `"` escaped by a backslash. In a word that starts with a
/// drive (`"C:…`) it reads backslashes as path separators instead, so such a word that has
/// one gets a leading space (bash skips it in a command).
pub fn msys_quote(arg: &str, out: &mut String) {
    let plain = !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=,+%".contains(c));
    if plain {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut chars = arg.chars();
    if let (Some(a), Some(':')) = (chars.next(), chars.next())
        && a.is_ascii_alphabetic()
        && arg.contains(['\\', '"'])
    {
        out.push(' ');
    }
    for c in arg.chars() {
        if c == '\\' || c == '"' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
}

/// The command line would pass the limit on Windows.
fn too_long(line: &CommandLine) -> bool {
    let program = line.program.to_string_lossy().encode_utf16().count() + 3;
    program + windows_args(&line.args, line.quote).encode_utf16().count() > LONG
}

/// `path` with `/`: MSYS reads it as the same Windows path, and no backslash needs
/// escaping.
fn slashes(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Write `text` to a new file under the spec's cache folder (`scripts/`), removing files
/// there older than a day first. `None` when it cannot be written: the command then goes
/// on the command line, and Windows refuses it with its own error.
fn script_file(spec: &ShellSpec, ext: &str, text: &[u8]) -> Option<PathBuf> {
    let dir = spec
        .cache
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("low"))
        .join("scripts");
    std::fs::create_dir_all(&dir).ok()?;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let now = SystemTime::now();
        for e in entries.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age > STALE);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let file = dir.join(format!(
        "command-{}-{:08x}.{ext}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::write(&file, text).ok()?;
    Some(file)
}
