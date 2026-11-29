//! The Review tab's work outside the model (plan-frontier 5.2): opening a changed file at a
//! line, with `[app] editor` (`"code -g {path}:{line}"`) or the system's default
//! application.
//!
//! Seam S3: a stub the EGUI-I lane fills in. The shell calls [`open`] for
//! `ReviewEffect::Open` with the session's folder; [`command`] is final.

use std::path::{Path, PathBuf};

/// The program and arguments `[app] editor` runs for `path` at `line`: the template split
/// at whitespace, each `{path}` and `{line}` filled in (`{line}` is 1 when there is none),
/// no shell. `None` for a blank template.
pub fn command(template: &str, path: &Path, line: Option<u32>) -> Option<(String, Vec<String>)> {
    let line = line.unwrap_or(1).to_string();
    let path = path.display().to_string();
    let mut parts = template
        .split_whitespace()
        .map(|p| p.replace("{path}", &path).replace("{line}", &line));
    let program = parts.next()?;
    Some((program, parts.collect()))
}

/// The file `path` of a session whose folder is `cwd`: as it is when absolute.
pub fn resolve(cwd: &Path, path: &str) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

/// Open `path` (of the session in `cwd`) at `line`.
///
/// Stub: does nothing yet. EGUI-I: run [`command`] of `editor` when it is set (spawned,
/// not waited for; a failure is a toast), else the system's default application.
pub fn open(_cwd: &Path, _path: &str, _line: Option<u32>, _editor: Option<&str>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_editor_template_takes_the_path_and_line() {
        let (program, args) =
            command("code -g {path}:{line}", Path::new("/p/src/a.rs"), Some(43)).unwrap();
        assert_eq!(program, "code");
        assert_eq!(args, ["-g", "/p/src/a.rs:43"]);
        assert_eq!(command("  ", Path::new("/a"), None), None);
        assert_eq!(
            resolve(Path::new("/p"), "src/a.rs"),
            Path::new("/p/src/a.rs")
        );
        assert_eq!(resolve(Path::new("/p"), "/q/b.rs"), Path::new("/q/b.rs"));
    }
}
