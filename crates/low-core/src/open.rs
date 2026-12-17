//! Opening things outside LOW: an address in the system browser, a file in its default
//! application, a file or folder in the file manager. `low`'s sign-in, its settings area
//! and the apps' links use these.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The system's opener for `arg`: `open` on macOS, the URL handler on Windows,
/// `xdg-open` elsewhere.
fn opener(arg: &std::ffi::OsStr) -> Command {
    if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(arg);
        c
    } else if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler").arg(arg);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(arg);
        c
    }
}

fn spawn(mut cmd: Command) -> Result<(), String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Open `url` in the system browser. It does not wait for the browser.
pub fn open_url(url: &str) -> Result<(), String> {
    spawn(opener(url.as_ref()))
}

/// Show a file or folder in the file manager: the folder itself, or the folder a file is
/// in (selected, on macOS).
pub fn reveal(path: &Path) -> Result<(), String> {
    if cfg!(target_os = "macos") && path.is_file() {
        let mut c = Command::new("open");
        c.arg("-R").arg(path);
        return spawn(c);
    }
    let dir = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    spawn(opener(dir.as_os_str()))
}

/// The file a link or reference names, for a session whose folder is `cwd`: `~` and `~/…`
/// in `home`, an absolute path as it is, anything else in `cwd`.
pub fn resolve(cwd: &Path, home: Option<&Path>, path: &str) -> PathBuf {
    let tilde = path
        .strip_prefix("~/")
        .or_else(|| path.strip_prefix("~\\").filter(|_| cfg!(windows)))
        .or_else(|| (path == "~").then_some(""));
    if let (Some(rest), Some(home)) = (tilde, home) {
        return home.join(rest);
    }
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

/// Open a file with the system's default application for its type, or a folder in the
/// file manager, never in the browser. When the system has no application for the file's
/// type (its opener ends in failure), the file is shown in the file manager instead. It
/// does not wait for the application. `Err` when the path is not there or no opener could
/// be started.
pub fn open_path(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("{} is not there", path.display()));
    }
    if path.is_dir() {
        return spawn(opener(path.as_os_str()));
    }
    let mut child = opener(path.as_os_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    // `open` and `xdg-open` end at once, in failure when no application takes the type.
    let file = path.to_path_buf();
    std::thread::spawn(move || {
        if child.wait().is_ok_and(|s| !s.success()) {
            let _ = reveal(&file);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_resolve_in_the_session_folder_or_home() {
        let cwd = Path::new("/p/proj");
        let home = Some(Path::new("/h/me"));
        assert_eq!(
            resolve(cwd, home, "out dir/my clip.mp4"),
            Path::new("/p/proj/out dir/my clip.mp4")
        );
        assert_eq!(resolve(cwd, home, "./a.txt"), Path::new("/p/proj/./a.txt"));
        assert_eq!(
            resolve(cwd, home, "~/Movies/a.mov"),
            Path::new("/h/me/Movies/a.mov")
        );
        assert_eq!(resolve(cwd, home, "~"), Path::new("/h/me"));
        assert_eq!(resolve(cwd, None, "~/a"), Path::new("/p/proj/~/a"));
        assert_eq!(
            resolve(cwd, home, "~other/a"),
            Path::new("/p/proj/~other/a")
        );
        #[cfg(unix)]
        assert_eq!(resolve(cwd, home, "/q/b.rs"), Path::new("/q/b.rs"));
    }

    #[test]
    fn a_path_that_is_not_there_is_not_opened() {
        let gone = std::env::temp_dir().join(format!("low-open-gone-{}", std::process::id()));
        let e = open_path(&gone).unwrap_err();
        assert!(e.ends_with("is not there"), "{e}");
    }
}
