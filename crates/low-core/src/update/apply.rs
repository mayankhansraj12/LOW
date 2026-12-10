//! Putting a staged update in place, as the last step before LOW exits (or right away
//! for `low update`). Each program is renamed over the old one, which moves aside first
//! so that a later failure puts everything back; on Windows the running program cannot
//! be deleted, so it stays as `<name>.exe.old` until the next start tidies it. LOW.app
//! is swapped with the new bundle in one step.

use super::stage::{Plan, Staged};
use super::tools::{self, Runner};
use low_types::InstallKind;
use std::path::{Path, PathBuf};

/// Put `staged` in place. The paths replaced; on failure the old version stays and the
/// staged files are deleted.
pub fn apply(staged: &Staged, runner: &dyn Runner) -> Result<Vec<PathBuf>, String> {
    let r = match &staged.plan {
        Plan::Files(files) => replace_all(files).map(|()| staged.replaces()),
        Plan::Bundle {
            staged: new,
            bundle,
        } => swap(new, bundle).map(|()| vec![bundle.clone()]),
        Plan::Download(_) => Ok(Vec::new()),
    };
    match &r {
        Ok(_) => {
            if staged.kind == InstallKind::WindowsInstaller {
                note_version(runner, &staged.place, &staged.version);
            }
        }
        Err(_) => staged.discard(),
    }
    r
}

#[cfg(target_os = "macos")]
fn swap(new: &Path, bundle: &Path) -> Result<(), String> {
    super::mac::swap(new, bundle)
}

#[cfg(not(target_os = "macos"))]
fn swap(_new: &Path, _bundle: &Path) -> Result<(), String> {
    Err("LOW.app is updated only on macOS".into())
}

/// Where the old `dest` goes while the new one takes its place.
fn aside(dest: &Path) -> PathBuf {
    if cfg!(windows) {
        let mut name = dest.file_name().unwrap_or_default().to_os_string();
        name.push(".old");
        dest.with_file_name(name)
    } else {
        let name = dest.file_name().unwrap_or_default().to_string_lossy();
        dest.with_file_name(super::stage::beside_name(&format!("{name}.old")))
    }
}

/// Rename each `(new, old)` over `old`; on a failure put back what was done.
fn replace_all(files: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for (new, old) in files {
        match replace(new, old) {
            Ok(backup) => done.push((old.clone(), backup)),
            Err(e) => {
                for (old, backup) in done.iter().rev() {
                    if let Some(b) = backup {
                        if cfg!(windows) {
                            let _ = std::fs::remove_file(old);
                        }
                        let _ = std::fs::rename(b, old);
                    }
                }
                return Err(format!(
                    "cannot replace {}: {e}. The old version stays",
                    old.display()
                ));
            }
        }
    }
    for (_, backup) in done {
        if let Some(b) = backup {
            // The running program on Windows cannot go: the next start removes it.
            let _ = std::fs::remove_file(b);
        }
    }
    Ok(())
}

/// Put `new` in place of `old`, moving `old` aside first; where it went.
fn replace(new: &Path, old: &Path) -> std::io::Result<Option<PathBuf>> {
    let backup = if old.exists() {
        let b = aside(old);
        let _ = std::fs::remove_file(&b);
        std::fs::rename(old, &b)?;
        Some(b)
    } else {
        None
    };
    if let Err(e) = std::fs::rename(new, old) {
        if let Some(b) = &backup {
            let _ = std::fs::rename(b, old);
        }
        return Err(e);
    }
    Ok(backup)
}

/// The installer's entry under Apps (`HKCU\…\Uninstall\LOW`).
const UNINSTALL_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\LOW";

/// Best effort: tell Windows' list of apps the new version, when its entry is the one of
/// the folder updated.
pub(crate) fn note_version(runner: &dyn Runner, dir: &Path, version: &str) -> bool {
    let reg = tools::reg_exe();
    let Ok(out) = runner.run(
        &reg,
        &tools::args(["query", UNINSTALL_KEY, "/v", "InstallLocation"]),
    ) else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let Some(location) = text.lines().find_map(|l| {
        let l = l.trim();
        let rest = l.strip_prefix("InstallLocation")?;
        let (_, value) = rest.split_once("REG_SZ")?;
        Some(value.trim().to_string())
    }) else {
        return false;
    };
    let norm = |p: &str| {
        p.trim()
            .trim_matches('"')
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    };
    if norm(&location) != norm(&dir.to_string_lossy()) {
        return false;
    }
    runner
        .run(
            &reg,
            &tools::args([
                "add",
                UNINSTALL_KEY,
                "/v",
                "DisplayVersion",
                "/d",
                version,
                "/f",
            ]),
        )
        .is_ok_and(|o| o.status.success())
}
