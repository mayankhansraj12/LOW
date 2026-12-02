//! The Review tab's work outside the model (plan-frontier 5.2): opening a changed file at a
//! line, with `[app] editor` (`"code -g {path}:{line}"`) or the system's default
//! application.
//!
//! The shell calls [`open`] for `ReviewEffect::Open` with the session's folder. Nothing is
//! waited for: the editor or the default application is spawned and left to run.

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

/// The system's own way to open a file with its default application: `open` on macOS,
/// `cmd /C start` on Windows, `xdg-open` elsewhere.
pub fn default_opener(file: &Path) -> (String, Vec<String>) {
    let file = file.display().to_string();
    if cfg!(target_os = "macos") {
        ("open".into(), vec![file])
    } else if cfg!(windows) {
        (
            "cmd".into(),
            vec!["/C".into(), "start".into(), String::new(), file],
        )
    } else {
        ("xdg-open".into(), vec![file])
    }
}

/// Open `path` (of the session in `cwd`) at `line`: with `[app] editor` when it is set,
/// else, or when the editor cannot be started, with the system's default application.
/// Spawned and not waited for (a thread reaps it). `Err`: what the shell's toast says when
/// the file is not there or nothing could be started ("Could not open src/lexer.rs: it is
/// not there any more").
pub fn open(cwd: &Path, path: &str, line: Option<u32>, editor: Option<&str>) -> Result<(), String> {
    let file = resolve(cwd, path);
    if !file.exists() {
        return Err(format!("Could not open {path}: it is not there any more"));
    }
    let mut tries = Vec::with_capacity(2);
    if let Some(c) = editor.and_then(|e| command(e, &file, line)) {
        tries.push(c);
    }
    tries.push(default_opener(&file));
    let mut last = None;
    for (program, args) in tries {
        match std::process::Command::new(&program)
            .args(&args)
            .current_dir(cwd)
            .stdin(std::process::Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
            Err(e) => last = Some(e),
        }
    }
    Err(failed(path, last.as_ref()))
}

/// The toast when a file could not be opened: "Could not open src/lexer.rs: …".
pub fn failed(path: &str, e: Option<&std::io::Error>) -> String {
    match e {
        Some(e) => format!("Could not open {path}: {}", plain(e)),
        None => format!("Could not open {path}"),
    }
}

/// An I/O error's words without the OS's error number: "No such file or directory".
fn plain(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.split_once(" (os error") {
        Some((head, _)) => head.to_string(),
        None => s,
    }
}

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
        let (program, args) = default_opener(Path::new("/p/src/a.rs"));
        assert!(!program.is_empty());
        assert_eq!(args.last().map(String::as_str), Some("/p/src/a.rs"));
    }

    /// A file that is gone, or a program that cannot start, is said in the toast's words.
    #[test]
    fn a_failure_is_said() {
        let dir = std::env::temp_dir().join(format!("low-fx-review-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(
            open(&dir, "src/gone.rs", Some(3), None),
            Err("Could not open src/gone.rs: it is not there any more".into())
        );
        let e = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert!(failed("a.rs", Some(&e)).starts_with("Could not open a.rs: "));
        // The system's own words for error 2, without "(os error 2)": macOS says "No such
        // file or directory", Windows "The system cannot find the file specified."
        let os = std::io::Error::from_raw_os_error(2);
        let words = os.to_string();
        let words = words.split(" (os error").next().unwrap();
        assert_eq!(
            failed("a.rs", Some(&os)),
            format!("Could not open a.rs: {words}")
        );
        assert_eq!(failed("a.rs", None), "Could not open a.rs");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
