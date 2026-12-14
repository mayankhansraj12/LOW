//! Windows paths for the classifier (plan-windows-shell 2.1): drive roots, `%TEMP%` and
//! `NUL` as fine, MSYS paths (`/c/Users/me`), the folders whose erasure cannot be undone,
//! and the credential stores under `%USERPROFILE%`, `%APPDATA%` and `%LOCALAPPDATA%`.
//!
//! Everything here works on strings, not on the disk, so the cmd and PowerShell dialects
//! read the same on every OS (and are tested on all three). A path is compared in its
//! "clean" form: lower case, `\` between parts, `.` and `..` resolved, no `\\?\` prefix,
//! no trailing `\` but a drive root's (`c:\`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// A path in its clean form (see the module's note). `.` and `..` are resolved lexically;
/// `..` never climbs above the root.
pub(super) fn clean(p: &str) -> String {
    let mut s = p.replace('/', "\\");
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\").or_else(|| s.strip_prefix(r"\\.\"))
        && !rest.eq_ignore_ascii_case("nul")
    {
        s = rest.to_string();
    }
    let s = s.to_lowercase();
    let (prefix, rest): (String, &str) = if let Some(rest) = s.strip_prefix(r"\\") {
        // `\\server\share`: the share is the root.
        let mut parts = rest.splitn(3, '\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        let tail = parts.next().unwrap_or("");
        (format!(r"\\{server}\{share}"), tail)
    } else if drive(&s).is_some() {
        let rest = &s[2..];
        (s[..2].to_string() + "\\", rest)
    } else if let Some(rest) = s.strip_prefix('\\') {
        ("\\".to_string(), rest)
    } else {
        (String::new(), s.as_str())
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|l| *l != "..") {
                    parts.pop();
                } else if prefix.is_empty() {
                    parts.push("..");
                }
            }
            p => parts.push(p),
        }
    }
    let joined = parts.join("\\");
    if prefix.starts_with(r"\\") {
        if joined.is_empty() {
            prefix
        } else {
            format!(r"{prefix}\{joined}")
        }
    } else {
        prefix + &joined
    }
}

/// `C:` at the start of `s`: its letter.
fn drive(s: &str) -> Option<char> {
    let mut ch = s.chars();
    let letter = ch.next()?;
    (letter.is_ascii_alphabetic() && ch.next() == Some(':')).then_some(letter)
}

/// A clean path is the root of a disk: `c:\`, `\`, or a share (`\\srv\share`).
pub(super) fn is_root(clean: &str) -> bool {
    clean == "\\"
        || (clean.len() == 3 && drive(clean).is_some() && clean.ends_with('\\'))
        || (clean.starts_with(r"\\") && clean[2..].matches('\\').count() <= 1)
}

/// `inner` is `dir` or inside it (both clean).
pub(super) fn under(inner: &str, dir: &str) -> bool {
    if dir.is_empty() {
        return false;
    }
    inner == dir
        || (inner.starts_with(dir) && (dir.ends_with('\\') || inner[dir.len()..].starts_with('\\')))
}

/// An MSYS path as Git Bash writes it, as Windows reads it: `/c/Users/me` is
/// `C:\Users\me`, `/c` is `C:\`.
pub(super) fn msys(arg: &str) -> Option<String> {
    let rest = arg.strip_prefix('/')?;
    let mut ch = rest.chars();
    let letter = ch.next().filter(char::is_ascii_alphabetic)?;
    let tail = ch.as_str();
    if !(tail.is_empty() || tail.starts_with('/')) {
        return None;
    }
    Some(format!(
        "{}:\\{}",
        letter.to_ascii_uppercase(),
        tail.trim_start_matches('/').replace('/', "\\")
    ))
}

/// A target that is no file at all: `NUL`, `$null`.
pub(super) fn is_null(arg: &str) -> bool {
    let a = arg.trim().to_ascii_lowercase();
    matches!(
        a.as_str(),
        "nul" | "nul:" | "$null" | r"\\.\nul" | "/dev/null" | "con" | "con:"
    )
}

/// A Windows path in its canonical form when it exists here (8.3 names made long, as
/// LOW's canonical workspace has them); as given otherwise, and on other OSes.
fn long(p: &str) -> String {
    if cfg!(windows) {
        super::canonical(Path::new(p)).display().to_string()
    } else {
        p.to_string()
    }
}

/// The folders a command line names by variable (`%TEMP%`, `$env:APPDATA`, `~`), as this
/// computer has them, or as a test gives them.
pub(super) struct WinEnv {
    /// Upper-case name, value as set.
    vars: Vec<(String, String)>,
    /// `%USERPROFILE%`, clean.
    home: Option<String>,
    /// The home folder as given and in its canonical form.
    homes: Vec<String>,
    /// The temporary folders, clean: writing there is fine.
    temps: Vec<String>,
    /// `C:\Windows`, `System32`, `C:\Program Files` and `(x86)`, clean.
    systems: Vec<String>,
    /// The credential stores, clean, and what each holds.
    stores: Vec<(String, &'static str)>,
}

impl WinEnv {
    /// The environment `env` describes, the home folder `home` when it has no
    /// `USERPROFILE`.
    pub(super) fn new(home: Option<&Path>, env: &dyn Fn(&str) -> Option<OsString>) -> Self {
        let get = |k: &str| {
            env(k)
                .map(|v| v.to_string_lossy().into_owned())
                .filter(|v| !v.is_empty())
        };
        let profile = get("USERPROFILE").or_else(|| home.map(|h| h.display().to_string()));
        let sysdrive = get("SystemDrive").unwrap_or_else(|| "C:".into());
        let under_home = |rest: &str| profile.as_ref().map(|p| format!(r"{p}\{rest}"));
        let windir = get("SystemRoot")
            .or_else(|| get("windir"))
            .unwrap_or_else(|| format!(r"{sysdrive}\Windows"));
        let pf = get("ProgramFiles").unwrap_or_else(|| format!(r"{sysdrive}\Program Files"));
        let pf86 =
            get("ProgramFiles(x86)").unwrap_or_else(|| format!(r"{sysdrive}\Program Files (x86)"));
        let appdata = get("APPDATA").or_else(|| under_home(r"AppData\Roaming"));
        let local = get("LOCALAPPDATA").or_else(|| under_home(r"AppData\Local"));
        let temp = get("TEMP").or_else(|| local.as_ref().map(|l| format!(r"{l}\Temp")));
        let mut vars: Vec<(String, String)> = Vec::new();
        let mut set = |k: &str, v: Option<String>| {
            if let Some(v) = v {
                vars.push((k.to_ascii_uppercase(), v));
            }
        };
        set("USERPROFILE", profile.clone());
        set("SYSTEMDRIVE", Some(sysdrive.clone()));
        set("SYSTEMROOT", Some(windir.clone()));
        set("WINDIR", Some(windir.clone()));
        set("PROGRAMFILES", Some(pf.clone()));
        set("PROGRAMFILES(X86)", Some(pf86.clone()));
        set("PROGRAMW6432", get("ProgramW6432").or(Some(pf.clone())));
        set("COMMONPROGRAMFILES", get("CommonProgramFiles"));
        set(
            "PROGRAMDATA",
            get("ProgramData").or_else(|| Some(format!(r"{sysdrive}\ProgramData"))),
        );
        set(
            "ALLUSERSPROFILE",
            get("ALLUSERSPROFILE").or_else(|| Some(format!(r"{sysdrive}\ProgramData"))),
        );
        set(
            "PUBLIC",
            get("PUBLIC").or_else(|| Some(format!(r"{sysdrive}\Users\Public"))),
        );
        set("APPDATA", appdata.clone());
        set("LOCALAPPDATA", local.clone());
        set("TEMP", temp.clone());
        set("TMP", get("TMP").or(temp.clone()));
        if let Some(p) = &profile {
            let c = clean(p);
            if let Some(d) = drive(&c) {
                set("HOMEDRIVE", Some(format!("{}:", d.to_ascii_uppercase())));
                set("HOMEPATH", Some(p[2..].to_string()));
            }
        }
        // Each as given and in its canonical form, which has the long names (`%TEMP%` is
        // often `C:\Users\RUNNER~1\…`, a canonical workspace `C:\Users\runneradmin\…`).
        let both = |p: &str| [clean(p), clean(&long(p))];
        let mut temps: Vec<String> = [temp, get("TMP"), local.map(|l| format!(r"{l}\Temp"))]
            .into_iter()
            .flatten()
            .flat_map(|t| both(&t))
            .collect();
        temps.sort();
        temps.dedup();
        let mut systems: Vec<String> = [
            windir.clone(),
            format!(r"{windir}\System32"),
            pf,
            pf86,
            format!(r"{sysdrive}\Users"),
        ]
        .iter()
        .map(|s| clean(s))
        .collect();
        systems.dedup();
        let stores = profile
            .as_deref()
            .map(|p| {
                super::sensitive_dirs(Path::new(p), env)
                    .into_iter()
                    .map(|(d, what)| (clean(&d.display().to_string()), what))
                    .collect()
            })
            .unwrap_or_default();
        let mut homes: Vec<String> = profile.iter().flat_map(|p| both(p)).collect();
        homes.dedup();
        Self {
            vars,
            home: profile.map(|p| clean(&p)),
            homes,
            temps,
            systems,
            stores,
        }
    }

    fn var(&self, name: &str) -> Option<&str> {
        let up = name.to_ascii_uppercase();
        self.vars
            .iter()
            .find(|(k, _)| *k == up)
            .map(|(_, v)| v.as_str())
    }
}

/// The Windows stores of `sensitive_dirs`: the folders under `%APPDATA%` and
/// `%LOCALAPPDATA%`, and the registry's own files under `%SystemRoot%`. Empty for a
/// variable that is not set (on macOS and Linux, all of them).
pub(super) fn windows_stores(
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Vec<(PathBuf, &'static str)> {
    let get = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut out = Vec::new();
    if let Some(roaming) = get("APPDATA") {
        for (dir, what) in [
            ("gcloud", "Google Cloud credentials"),
            ("gnupg", "GPG keys"),
            (r"Microsoft\Credentials", "Windows saved passwords"),
            (
                r"Microsoft\Protect",
                "Windows' master keys for saved secrets",
            ),
            (r"Microsoft\Vault", "Windows saved passwords"),
            (r"Microsoft\Crypto", "your certificates' private keys"),
            ("GitHub CLI", "GitHub CLI's token"),
            (r"Mozilla\Firefox\Profiles", "Firefox's saved passwords"),
        ] {
            out.push((roaming.join(dir), what));
        }
    }
    if let Some(local) = get("LOCALAPPDATA") {
        for (dir, what) in [
            (r"Microsoft\Credentials", "Windows saved passwords"),
            (r"Microsoft\Vault", "Windows saved passwords"),
            (r"Google\Chrome\User Data", "Chrome's saved passwords"),
            (r"Microsoft\Edge\User Data", "Edge's saved passwords"),
            (
                r"BraveSoftware\Brave-Browser\User Data",
                "Brave's saved passwords",
            ),
            (r"Vivaldi\User Data", "Vivaldi's saved passwords"),
            (r"Chromium\User Data", "Chromium's saved passwords"),
        ] {
            out.push((local.join(dir), what));
        }
    }
    if let Some(root) = get("SystemRoot") {
        out.push((
            root.join(r"System32\config"),
            "the registry's password hashes",
        ));
    }
    out
}

/// Where a Windows command line runs, as far as the classifier can follow it.
#[derive(Clone)]
pub(super) struct WinCx<'a> {
    pub(super) env: &'a WinEnv,
    /// The workspace, clean.
    workspace: String,
    /// `None` once a `cd` went somewhere the classifier cannot tell.
    cwd: Option<String>,
    stack: Vec<Option<String>>,
    /// Git Bash: `/c/Users` is `C:\Users`.
    msys: bool,
}

impl<'a> WinCx<'a> {
    pub(super) fn new(env: &'a WinEnv, workspace: &Path, cwd: Option<&Path>) -> Self {
        let workspace = clean(&workspace.display().to_string());
        Self {
            env,
            cwd: Some(
                cwd.map(|c| clean(&c.display().to_string()))
                    .unwrap_or_else(|| workspace.clone()),
            ),
            workspace,
            stack: Vec::new(),
            msys: false,
        }
    }

    /// For Git Bash's arguments: MSYS paths read as Windows paths.
    pub(super) fn with_msys(mut self) -> Self {
        self.msys = true;
        self
    }

    /// `%NAME%`, `$env:NAME`, `${env:NAME}`, `$HOME`, `$PWD` and a leading `~` replaced.
    /// `None` when a variable is unknown (`%X%`, `!X!`, `$x`): the path cannot be told.
    fn expand(&self, arg: &str) -> Option<String> {
        let mut s = arg.trim().to_string();
        if s == "~" || s.starts_with("~\\") || s.starts_with("~/") {
            s = format!("{}{}", self.env.var("USERPROFILE")?, &s[1..]);
        }
        let mut out = String::with_capacity(s.len());
        let c: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < c.len() {
            match c[i] {
                '%' => {
                    let end = c[i + 1..].iter().position(|&x| x == '%')?;
                    let name: String = c[i + 1..i + 1 + end].iter().collect();
                    out.push_str(self.env.var(&name)?);
                    i += end + 2;
                }
                '!' if c[i + 1..].iter().position(|&x| x == '!').is_some_and(|e| {
                    e > 0
                        && c[i + 1..i + 1 + e]
                            .iter()
                            .all(|x| x.is_ascii_alphanumeric() || *x == '_')
                }) =>
                {
                    return None;
                }
                '$' => {
                    let rest: String = c[i + 1..].iter().collect();
                    let lower = rest.to_ascii_lowercase();
                    let (name, len) = if let Some(r) = lower.strip_prefix("{env:") {
                        let end = r.find('}')?;
                        (rest[5..5 + end].to_string(), 6 + end)
                    } else if let Some(r) = lower.strip_prefix("env:") {
                        let end = r
                            .find(|x: char| !(x.is_ascii_alphanumeric() || x == '_'))
                            .unwrap_or(r.len());
                        (rest[4..4 + end].to_string(), 4 + end)
                    } else {
                        let end = lower
                            .find(|x: char| !(x.is_ascii_alphanumeric() || x == '_'))
                            .unwrap_or(lower.len());
                        match &lower[..end] {
                            "home" => ("USERPROFILE".to_string(), end),
                            "pwd" => {
                                out.push_str(self.cwd.as_deref()?);
                                i += 1 + end;
                                continue;
                            }
                            _ => return None,
                        }
                    };
                    out.push_str(self.env.var(&name)?);
                    i += 1 + len;
                }
                ch => {
                    out.push(ch);
                    i += 1;
                }
            }
        }
        Some(out)
    }

    /// A path argument, clean and absolute; `None` when it cannot be told or is no file
    /// (`NUL`, `HKLM:\…`, `Env:`, a URL).
    pub(super) fn path(&self, arg: &str) -> Option<String> {
        let mut s = self.expand(arg)?;
        if self.msys
            && let Some(w) = msys(&s)
        {
            s = w;
        }
        let s = s.trim();
        if s.is_empty() || is_null(s) {
            return None;
        }
        let lower = s.to_ascii_lowercase();
        let s = lower
            .strip_prefix(r"microsoft.powershell.core\filesystem::")
            .or_else(|| lower.strip_prefix("filesystem::"))
            .unwrap_or(&lower);
        // A provider (`HKLM:`, `Env:`, `Temp:`) or a URL (`https:`): no file, but `Temp:`.
        if let Some(colon) = s.find(':')
            && colon > 1
            && s[..colon]
                .chars()
                .all(|x| x.is_ascii_alphanumeric() || x == '_')
        {
            if &s[..colon] == "temp" {
                let t = self.env.temps.first()?;
                return Some(clean(&format!(r"{t}\{}", &s[colon + 1..])));
            }
            return None;
        }
        let abs = if drive(s).is_some() {
            // `C:x` is relative to C:'s folder; read it as `C:\x`.
            if s.len() > 2 && !s[2..].starts_with(['\\', '/']) {
                format!(r"{}\{}", &s[..2], &s[2..])
            } else {
                s.to_string()
            }
        } else if s.starts_with(r"\\") || s.starts_with("//") {
            s.to_string()
        } else if s.starts_with(['\\', '/']) {
            match self.cwd.as_deref().and_then(drive) {
                Some(d) => format!("{d}:{s}"),
                None => s.to_string(),
            }
        } else {
            format!(r"{}\{s}", self.cwd.as_deref()?)
        };
        Some(clean(&abs))
    }

    /// The command runs at the root of a disk, in the home folder or above it, or in a
    /// Windows folder.
    pub(super) fn at_root(&self) -> bool {
        self.cwd.as_deref().is_some_and(|c| self.critical(c))
    }

    /// Erasing this folder cannot be undone: a disk's root, the home folder or a folder
    /// above it, `C:\Windows`, `System32`, `C:\Program Files` or `C:\Users`.
    pub(super) fn critical(&self, clean: &str) -> bool {
        is_root(clean)
            || self.env.homes.iter().any(|h| under(h, clean))
            || self.env.systems.iter().any(|s| under(s, clean))
    }

    /// Deleting `target` erases a critical folder (above) or everything in one
    /// (`C:\*`, `%USERPROFILE%\*.*`, or `*` while the command runs in one).
    pub(super) fn erases(&self, target: &str) -> bool {
        let t = target.trim();
        if matches!(
            t,
            "*" | "*.*" | "." | ".\\" | "./" | ".\\*" | "./*" | ".\\*.*" | "./*.*"
        ) {
            return self.at_root();
        }
        let base = ["\\*.*", "/*.*", "\\*", "/*"]
            .iter()
            .find_map(|s| t.strip_suffix(s))
            .map(|b| {
                if b.ends_with(':') {
                    format!("{b}\\")
                } else {
                    b.to_string()
                }
            })
            .unwrap_or_else(|| t.to_string());
        // A wildcard (not the `?` of a `\\?\` prefix) names some files, not the folder.
        if base
            .strip_prefix(r"\\?\")
            .unwrap_or(&base)
            .contains(['*', '?'])
        {
            return false;
        }
        let base = if base.is_empty() { "\\" } else { base.as_str() };
        self.path(base).is_some_and(|p| self.critical(&p))
    }

    /// `takeown /r` or `icacls /T` here changes system files: a disk's root, `C:\Windows`,
    /// `C:\Program Files` or `C:\Users` (or everything in one).
    pub(super) fn system(&self, target: &str) -> bool {
        let t = target.trim();
        let base = ["\\*", "/*"]
            .iter()
            .find_map(|s| t.strip_suffix(s))
            .unwrap_or(t);
        let base = if base.ends_with(':') {
            format!("{base}\\")
        } else {
            base.to_string()
        };
        self.path(&base)
            .is_some_and(|p| is_root(&p) || self.env.systems.contains(&p))
    }

    /// Whether a path argument points outside the workspace (the temp folders and `NUL`
    /// are fine).
    pub(super) fn outside(&self, arg: &str) -> bool {
        self.path(arg).is_some_and(|p| {
            !under(&p, &self.workspace) && !self.env.temps.iter().any(|t| under(&p, t))
        })
    }

    /// A search from here reads the whole disk: a root, `C:\Users` or the home folder.
    pub(super) fn whole_disk(&self, arg: &str) -> bool {
        self.path(arg)
            .is_some_and(|p| is_root(&p) || self.env.homes.iter().any(|h| under(h, &p)))
    }

    /// The credential store `arg` is in, and what it holds.
    pub(super) fn store(&self, arg: &str) -> Option<&'static str> {
        let p = self.path(arg)?;
        self.env
            .stores
            .iter()
            .find(|(d, _)| under(&p, d))
            .map(|(_, what)| *what)
    }

    /// `cd`'s target, followed. Returns whether it stays inside the workspace.
    pub(super) fn cd(&mut self, target: Option<&str>) -> bool {
        self.cwd = match target {
            None => self.env.home.clone(),
            Some("-") => None,
            Some(t) => self.path(t),
        };
        self.inside()
    }

    pub(super) fn push(&mut self, target: Option<&str>) -> bool {
        self.stack.push(self.cwd.clone());
        self.cd(target)
    }

    pub(super) fn pop(&mut self) -> bool {
        self.cwd = self.stack.pop().flatten();
        self.inside()
    }

    fn inside(&self) -> bool {
        self.cwd
            .as_deref()
            .is_some_and(|c| under(c, &self.workspace))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(k: &str) -> Option<OsString> {
        let v = match k {
            "USERPROFILE" => r"C:\Users\Me",
            "APPDATA" => r"C:\Users\Me\AppData\Roaming",
            "LOCALAPPDATA" => r"C:\Users\Me\AppData\Local",
            "TEMP" => r"C:\Users\Me\AppData\Local\Temp",
            "SystemRoot" => r"C:\Windows",
            _ => return None,
        };
        Some(v.into())
    }

    #[test]
    fn paths_are_cleaned() {
        assert_eq!(clean(r"C:\Users\Me\..\X\.\y\"), r"c:\users\x\y");
        assert_eq!(clean("C:/"), r"c:\");
        assert_eq!(clean("C:"), r"c:\");
        assert_eq!(clean(r"\\?\C:\Windows"), r"c:\windows");
        assert_eq!(clean(r"\\srv\share\a\.."), r"\\srv\share");
        assert_eq!(clean(r"C:\.."), r"c:\");
        assert_eq!(clean(r"..\a"), r"..\a");
        assert!(is_root(r"c:\") && is_root("\\") && is_root(r"\\srv\share"));
        assert!(!is_root(r"c:\x") && !is_root(r"\\srv\share\x"));
        assert!(under(r"c:\a\b", r"c:\a") && under(r"c:\a", r"c:\"));
        assert!(!under(r"c:\ab", r"c:\a"));
        assert_eq!(msys("/c/Users/me").as_deref(), Some(r"C:\Users\me"));
        assert_eq!(msys("/c").as_deref(), Some(r"C:\"));
        assert_eq!(msys("/tmp"), None);
    }

    /// Windows' `Path` keeps case and the `\\?\` prefix when it compares (the spike, on
    /// windows-latest): the clean forms compare as Windows finds files.
    #[test]
    fn windows_paths_compare_without_case_or_the_verbatim_prefix() {
        assert!(under(&clean(r"C:\Users\Someone\x"), &clean(r"c:\users")));
        assert_eq!(clean(r"\\?\C:\Users\Someone"), clean("c:/USERS/someone/"));
        assert_eq!(clean(r"\\?\UNC\Srv\Share\x"), clean(r"\\srv\share\X"));
        let e = WinEnv::new(None, &|k| match k {
            "USERPROFILE" => Some(r"C:\Users\Me".into()),
            "TEMP" => Some(r"C:\USERS\ME\APPDATA\LOCAL\TEMP".into()),
            _ => None,
        });
        let cx = WinCx::new(&e, Path::new(r"\\?\C:\Work\Proj"), None);
        assert!(!cx.outside(r"c:\work\proj\src\a.rs"));
        assert!(!cx.outside(r"C:/WORK/PROJ/b"));
        assert!(!cx.outside(r"c:\users\me\appdata\local\temp\x.txt"));
        assert!(cx.outside(r"C:\Work\Project2"));
        assert!(cx.erases(r"c:\USERS\me"), "{:?}", cx.path(r"c:\USERS\me"));
        assert!(cx.erases(r"\\?\C:\"), "{:?}", cx.path(r"\\?\C:\"));
    }

    #[test]
    fn a_command_line_names_folders_by_variable() {
        let e = WinEnv::new(None, &env);
        let cx = WinCx::new(&e, Path::new(r"C:\work\proj"), None);
        assert_eq!(cx.path("%USERPROFILE%").as_deref(), Some(r"c:\users\me"));
        assert_eq!(
            cx.path("$env:TEMP\\x").as_deref(),
            Some(r"c:\users\me\appdata\local\temp\x")
        );
        assert_eq!(
            cx.path("${env:APPDATA}").as_deref(),
            Some(r"c:\users\me\appdata\roaming")
        );
        assert_eq!(cx.path("~").as_deref(), Some(r"c:\users\me"));
        assert_eq!(cx.path(r"..\other").as_deref(), Some(r"c:\work\other"));
        assert_eq!(cx.path(r"\x").as_deref(), Some(r"c:\x"));
        assert_eq!(cx.path("%NOPE%\\x"), None);
        assert_eq!(cx.path("$x"), None);
        assert_eq!(cx.path("HKLM:\\SOFTWARE"), None);
        assert_eq!(cx.path("https://x.example/a"), None);
        assert_eq!(cx.path("NUL"), None);
        assert!(cx.erases(r"C:\") && cx.erases("C:") && cx.erases(r"C:\*"));
        assert!(cx.erases("%USERPROFILE%") && cx.erases(r"C:\Users") && cx.erases(r"C:\Windows"));
        assert!(!cx.erases(r"C:\work\proj\build") && !cx.erases("*"));
        assert!(cx.outside(r"C:\Users\Me\x") && !cx.outside("%TEMP%\\x") && !cx.outside("src"));
        assert_eq!(
            cx.store(r"%LOCALAPPDATA%\Google\Chrome\User Data\Default\Login Data"),
            Some("Chrome's saved passwords")
        );
        assert_eq!(cx.store(r"~\.ssh\id_rsa"), Some("SSH keys"));
        let mut root = cx.clone();
        assert!(!root.cd(Some(r"C:\")));
        assert!(root.erases("*") && root.erases("."));
    }
}
