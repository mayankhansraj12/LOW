//! Opening things outside LOW: an address in the system browser, a file or folder in the
//! file manager. `low`'s sign-in, its settings area and the apps' links use these.

use std::path::Path;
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
