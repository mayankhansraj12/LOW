//! Running the tools a bundle needs. Each command is echoed to stderr first, the way one
//! would type it, so a CI log shows exactly what ran; secrets are shown as `***`.

use std::ffi::OsStr;
use std::process::{Command, ExitStatus, Stdio};

/// Run `cmd` and fail unless it exits 0.
pub fn run(cmd: &mut Command) -> Result<(), String> {
    run_redacted(cmd, &[])
}

pub fn run_redacted(cmd: &mut Command, secrets: &[String]) -> Result<(), String> {
    let shown = show(cmd, secrets);
    eprintln!("$ {shown}");
    let status = cmd.status().map_err(|e| cannot_run(cmd, e))?;
    check(status, &shown)
}

/// Run `cmd` and return its standard output; its standard error passes through.
pub fn output(cmd: &mut Command) -> Result<String, String> {
    let (status, stdout) = capture(cmd, &[])?;
    check(status, &show(cmd, &[]))?;
    Ok(stdout)
}

/// Run `cmd` and return how it exited and its standard output, whatever the exit status.
pub fn capture(cmd: &mut Command, secrets: &[String]) -> Result<(ExitStatus, String), String> {
    eprintln!("$ {}", show(cmd, secrets));
    let out = cmd
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| cannot_run(cmd, e))?;
    let stdout = String::from_utf8(out.stdout)
        .map_err(|_| format!("{} printed something that is not UTF-8", program(cmd)))?;
    Ok((out.status, stdout))
}

fn check(status: ExitStatus, shown: &str) -> Result<(), String> {
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{shown}` failed ({status})"))
    }
}

fn program(cmd: &Command) -> String {
    cmd.get_program().to_string_lossy().into_owned()
}

fn cannot_run(cmd: &Command, e: std::io::Error) -> String {
    format!("cannot run {}: {e}", program(cmd))
}

/// The command as a shell line: variables it sets, the program, the arguments; each
/// quoted when needed, and any of `secrets` replaced by `***`.
pub fn show(cmd: &Command, secrets: &[String]) -> String {
    let secret = |s: &OsStr| secrets.iter().any(|x| !x.is_empty() && OsStr::new(x) == s);
    let mut parts: Vec<String> = cmd
        .get_envs()
        .filter_map(|(k, v)| v.map(|v| format!("{}={}", k.to_string_lossy(), quote(v))))
        .collect();
    parts.push(quote(cmd.get_program()));
    for arg in cmd.get_args() {
        parts.push(if secret(arg) {
            "***".to_string()
        } else {
            quote(arg)
        });
    }
    parts.join(" ")
}

fn quote(s: &OsStr) -> String {
    let s = s.to_string_lossy();
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c);
    if !s.is_empty() && s.chars().all(plain) {
        s.into_owned()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn show_quotes_like_a_shell_and_hides_secrets() {
        let mut cmd = Command::new("codesign");
        cmd.env(
            "DEVELOPER_DIR",
            "/Applications/Xcode.app/Contents/Developer",
        )
        .args([
            "--sign",
            "Developer ID Application: A (T)",
            "--password",
            "hunter2",
        ])
        .arg("it's")
        .arg("");
        let line = show(&cmd, &["hunter2".to_string(), String::new()]);
        assert_eq!(
            line,
            "DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer codesign --sign \
             'Developer ID Application: A (T)' --password *** 'it'\\''s' ''"
        );
    }

    #[cfg(unix)]
    #[test]
    fn run_reports_the_exit_status() {
        assert_eq!(run(&mut Command::new("true")), Ok(()));
        let err = run(&mut Command::new("false")).unwrap_err();
        assert!(err.starts_with("`false` failed"), "{err}");
        assert_eq!(output(Command::new("echo").arg("hi")).unwrap(), "hi\n");
        let (status, out) =
            capture(Command::new("sh").args(["-c", "echo x; exit 3"]), &[]).unwrap();
        assert_eq!((status.code(), out.as_str()), (Some(3), "x\n"));
    }

    #[test]
    fn a_missing_program_is_an_error() {
        let err = run(&mut Command::new("no-such-program-for-xtask")).unwrap_err();
        assert!(
            err.starts_with("cannot run no-such-program-for-xtask"),
            "{err}"
        );
    }
}
