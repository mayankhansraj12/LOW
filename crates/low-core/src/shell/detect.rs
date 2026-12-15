//! Finding the shell (plan-windows-shell 2.1). It only looks for files: no program is run.
//!
//! - **macOS and Linux.** `/bin/bash`, else `/bin/sh`.
//! - **Windows, `auto`.** The first of:
//!   1. Git Bash: `bin\bash.exe` under the Git for Windows that `git.exe` on `PATH` belongs
//!      to (`<root>\cmd\git.exe`, `<root>\bin\git.exe`, `<root>\mingw64\bin\git.exe`), then
//!      `%ProgramFiles%\Git`, `%ProgramW6432%\Git`, `%ProgramFiles(x86)%\Git`,
//!      `%LocalAppData%\Programs\Git` and Scoop's `%USERPROFILE%\scoop\apps\git\current`.
//!      Never a `bash.exe` under the Windows folder or `WindowsApps`: those start WSL.
//!   2. PowerShell 7: `pwsh.exe` on `PATH`, then `%ProgramFiles%\PowerShell\7\pwsh.exe`.
//!   3. Windows PowerShell 5.1: `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`.
//!
//!   `cmd` runs only when chosen, or when none of them is there.
//! - **Windows, a shell chosen** (`git-bash`, `pwsh`, `powershell`, `cmd`). `[shell] path`
//!   when that file is there, else where `auto` would look for that shell. A chosen shell
//!   that is not found falls back to `auto`, and the spec remembers which was missing.
//!
//! The environment is a parameter ([`Env`]), so the Windows rules are tested on every OS
//! ([`FakeEnv`]). Windows paths are handled as text with `\`, whatever the host's own.

use crate::config::ShellConfig;
use low_types::{ShellChoice, ShellKind};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::PathBuf;

/// What finding a shell looks at.
pub trait Env {
    /// The shell is looked for as on Windows.
    fn windows(&self) -> bool;
    /// An environment variable (case does not matter on Windows).
    fn var(&self, name: &str) -> Option<OsString>;
    /// A file (or an app execution alias) is there.
    fn is_file(&self, path: &str) -> bool;
    /// LOW's cache folder: long scripts and PowerShell's module cache go under it.
    fn cache_dir(&self) -> Option<PathBuf>;
}

/// This computer.
pub struct System;

impl Env for System {
    fn windows(&self) -> bool {
        cfg!(windows)
    }

    fn var(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name).filter(|v| !v.is_empty())
    }

    fn is_file(&self, path: &str) -> bool {
        // `symlink_metadata`: an app execution alias (a Store install's `pwsh.exe`) cannot
        // be followed, but it starts.
        std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir())
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        Some(crate::config::Paths::resolve().cache)
    }
}

/// A made-up computer, for tests: its variables and files, nothing else.
#[derive(Clone, Debug, Default)]
pub struct FakeEnv {
    pub windows: bool,
    vars: BTreeMap<String, OsString>,
    files: BTreeSet<String>,
    pub cache: Option<PathBuf>,
}

impl FakeEnv {
    /// A Windows computer with `SystemRoot` at `C:\Windows` and nothing installed.
    pub fn windows() -> FakeEnv {
        FakeEnv {
            windows: true,
            ..FakeEnv::default()
        }
        .var("SystemRoot", r"C:\Windows")
    }

    /// A unix computer with nothing installed.
    pub fn unix() -> FakeEnv {
        FakeEnv::default()
    }

    pub fn var(mut self, name: &str, value: &str) -> FakeEnv {
        self.vars.insert(name.to_ascii_lowercase(), value.into());
        self
    }

    pub fn file(mut self, path: &str) -> FakeEnv {
        self.files.insert(path.to_ascii_lowercase());
        self
    }

    pub fn cache(mut self, dir: impl Into<PathBuf>) -> FakeEnv {
        self.cache = Some(dir.into());
        self
    }
}

impl Env for FakeEnv {
    fn windows(&self) -> bool {
        self.windows
    }

    fn var(&self, name: &str) -> Option<OsString> {
        self.vars.get(&name.to_ascii_lowercase()).cloned()
    }

    fn is_file(&self, path: &str) -> bool {
        self.files.contains(&path.to_ascii_lowercase())
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        self.cache.clone()
    }
}

/// What resolution found: the shell, and the chosen one when it was not there.
pub(crate) struct Found {
    pub kind: ShellKind,
    pub program: PathBuf,
    pub missing: Option<ShellChoice>,
}

/// The shell for `cfg` on `env`'s computer.
pub(crate) fn resolve(cfg: &ShellConfig, env: &dyn Env) -> Found {
    if !env.windows() {
        let (kind, program) = if env.is_file("/bin/bash") {
            (ShellKind::Bash, "/bin/bash")
        } else {
            (ShellKind::Sh, "/bin/sh")
        };
        return Found {
            kind,
            program: PathBuf::from(program),
            missing: None,
        };
    }
    let given = cfg
        .path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|p| env.is_file(p));
    let chosen = match cfg.windows {
        ShellChoice::Auto => given
            .as_deref()
            .and_then(|p| kind_of_file(p).map(|k| (k, p.to_string()))),
        ShellChoice::GitBash => given
            .map(|p| (ShellKind::GitBash, p))
            .or_else(|| git_bash(env).map(|p| (ShellKind::GitBash, p))),
        ShellChoice::Pwsh => given
            .map(|p| (ShellKind::Pwsh, p))
            .or_else(|| pwsh(env).map(|p| (ShellKind::Pwsh, p))),
        ShellChoice::Powershell => given
            .map(|p| (ShellKind::Powershell, p))
            .or_else(|| powershell(env).map(|p| (ShellKind::Powershell, p))),
        ShellChoice::Cmd => Some((ShellKind::Cmd, given.unwrap_or_else(|| cmd(env)))),
    };
    if let Some((kind, program)) = chosen {
        return Found {
            kind,
            program: PathBuf::from(program),
            missing: None,
        };
    }
    let missing = (cfg.windows != ShellChoice::Auto).then_some(cfg.windows);
    let (kind, program) = git_bash(env)
        .map(|p| (ShellKind::GitBash, p))
        .or_else(|| pwsh(env).map(|p| (ShellKind::Pwsh, p)))
        .or_else(|| powershell(env).map(|p| (ShellKind::Powershell, p)))
        .unwrap_or_else(|| (ShellKind::Cmd, cmd(env)));
    Found {
        kind,
        program: PathBuf::from(program),
        missing,
    }
}

/// The shell a `[shell] path` names, by its file name; `None` when it is none LOW knows.
fn kind_of_file(path: &str) -> Option<ShellKind> {
    let name = file_name(path).to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    match name {
        "bash" | "sh" => Some(ShellKind::GitBash),
        "pwsh" => Some(ShellKind::Pwsh),
        "powershell" => Some(ShellKind::Powershell),
        "cmd" => Some(ShellKind::Cmd),
        _ => None,
    }
}

/// Git for Windows' `bin\bash.exe`, which sets the PATH Git's tools need.
fn git_bash(env: &dyn Env) -> Option<String> {
    let system_root = env
        .var("SystemRoot")
        .map(|v| v.to_string_lossy().into_owned());
    let usable = |p: &str| env.is_file(p) && !starts_wsl(p, system_root.as_deref());
    // The Git that `git.exe` on PATH belongs to: its folder, or one or two above.
    for dir in path_dirs(env) {
        if !env.is_file(&join(&dir, "git.exe")) {
            continue;
        }
        let mut root = Some(dir.as_str());
        for _ in 0..3 {
            let Some(r) = root else { break };
            // `usr\bin\bash.exe` is MSYS's own, without the PATH Git sets up.
            if !file_name(r).eq_ignore_ascii_case("usr") {
                let bash = join(&join(r, "bin"), "bash.exe");
                if usable(&bash) {
                    return Some(bash);
                }
            }
            root = parent(r);
        }
    }
    let known = [
        ("ProgramFiles", r"Git"),
        ("ProgramW6432", r"Git"),
        ("ProgramFiles(x86)", r"Git"),
        ("LocalAppData", r"Programs\Git"),
        ("USERPROFILE", r"scoop\apps\git\current"),
    ];
    known.iter().find_map(|(var, sub)| {
        let base = env.var(var)?.to_string_lossy().into_owned();
        let bash = join(&join(&join(&base, sub), "bin"), "bash.exe");
        usable(&bash).then_some(bash)
    })
}

/// A `bash.exe` that starts WSL: under the Windows folder (`System32\bash.exe`) or an
/// app execution alias in `WindowsApps`.
fn starts_wsl(path: &str, system_root: Option<&str>) -> bool {
    let p = path.to_ascii_lowercase().replace('/', "\\");
    let root = system_root
        .unwrap_or(r"C:\Windows")
        .to_ascii_lowercase()
        .replace('/', "\\");
    let root = root.trim_end_matches('\\');
    p.starts_with(&format!("{root}\\")) || p.contains(r"\windowsapps\")
}

/// PowerShell 7: `pwsh.exe` on PATH, then where its installer puts it.
fn pwsh(env: &dyn Env) -> Option<String> {
    path_dirs(env)
        .into_iter()
        .map(|d| join(&d, "pwsh.exe"))
        .find(|p| env.is_file(p))
        .or_else(|| {
            ["ProgramFiles", "ProgramW6432"].iter().find_map(|var| {
                let base = env.var(var)?.to_string_lossy().into_owned();
                let p = join(&join(&join(&base, "PowerShell"), "7"), "pwsh.exe");
                env.is_file(&p).then_some(p)
            })
        })
}

/// Windows PowerShell 5.1, where Windows keeps it.
fn powershell(env: &dyn Env) -> Option<String> {
    let p = join(&system32(env), r"WindowsPowerShell\v1.0\powershell.exe");
    env.is_file(&p).then_some(p)
}

/// `cmd.exe` by its full path, so no folder on PATH can stand in for it.
fn cmd(env: &dyn Env) -> String {
    let p = join(&system32(env), "cmd.exe");
    if env.is_file(&p) {
        p
    } else {
        "cmd.exe".to_string()
    }
}

fn system32(env: &dyn Env) -> String {
    let root = env
        .var("SystemRoot")
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_else(|| r"C:\Windows".to_string());
    join(&root, "System32")
}

/// The folders on `PATH`, split as Windows does (`;`, quotes around a folder dropped).
fn path_dirs(env: &dyn Env) -> Vec<String> {
    let Some(path) = env.var("PATH") else {
        return Vec::new();
    };
    path.to_string_lossy()
        .split(';')
        .map(|d| d.trim().trim_matches('"'))
        .filter(|d| !d.is_empty())
        .map(String::from)
        .collect()
}

/// `dir\name` with Windows' separator.
fn join(dir: &str, name: &str) -> String {
    let dir = dir.trim_end_matches(['\\', '/']);
    format!("{dir}\\{name}")
}

/// The folder above `path`; `None` at a drive's root.
fn parent(path: &str) -> Option<&str> {
    let p = path.trim_end_matches(['\\', '/']);
    let i = p.rfind(['\\', '/'])?;
    let up = &p[..i];
    (!up.is_empty() && !up.ends_with(':')).then_some(up)
}

fn file_name(path: &str) -> &str {
    let p = path.trim_end_matches(['\\', '/']);
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}
