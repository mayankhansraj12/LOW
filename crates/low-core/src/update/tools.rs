//! The system's programs an update runs, each by its absolute path so that nothing on
//! `PATH` stands in for them: `hdiutil`, `ditto`, `codesign` and `open` on macOS, and
//! `reg.exe` on Windows. They run through a [`Runner`], which tests replace.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

/// Mounts and unmounts the Mac app's disk image.
pub const HDIUTIL: &str = "/usr/bin/hdiutil";
/// Copies an app bundle with its attributes and signature.
pub const DITTO: &str = "/usr/bin/ditto";
/// Checks an app bundle's signature.
pub const CODESIGN: &str = "/usr/bin/codesign";
/// Opens the app again after an update.
pub const OPEN: &str = "/usr/bin/open";
/// Reads a binary Info.plist.
pub const PLUTIL: &str = "/usr/bin/plutil";

/// Windows' `reg.exe`, under `%SystemRoot%`.
pub fn reg_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .filter(|r| !r.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join("reg.exe")
}

/// Runs a system program and waits for it.
pub trait Runner: Send + Sync {
    /// Run `program` with `args`, its input empty, and return what it wrote.
    fn run(&self, program: &Path, args: &[OsString]) -> std::io::Result<Output>;
}

/// The real programs.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

impl Runner for System {
    fn run(&self, program: &Path, args: &[OsString]) -> std::io::Result<Output> {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
    }
}

/// The real programs, shared.
pub fn system() -> Arc<dyn Runner> {
    Arc::new(System)
}

/// `args` as the [`Runner`] takes them.
pub fn args<I, S>(items: I) -> Vec<OsString>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    items.into_iter().map(Into::into).collect()
}

/// What a program wrote to stderr (or else stdout), trimmed, for an error message.
pub fn said(out: &Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if err.is_empty() {
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    } else {
        err
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_named_by_absolute_paths() {
        for t in [HDIUTIL, DITTO, CODESIGN, OPEN, PLUTIL] {
            assert!(t.starts_with("/usr/bin/"), "{t}");
        }
        assert!(
            reg_exe().ends_with("System32/reg.exe") || reg_exe().ends_with(r"System32\reg.exe")
        );
    }
}
