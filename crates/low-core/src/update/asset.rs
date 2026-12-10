//! The release's file for this computer, named as the release workflow names them
//! (.github/workflows/release.yml), and the `SHA256SUMS` line that checks it.

use std::path::Path;

/// The release target of this build (`aarch64-apple-darwin`, ...), or `None` where LOW
/// has no release. An Intel build that runs under Rosetta takes the Apple silicon one.
pub fn target() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") || rosetta() {
            Some("aarch64-apple-darwin")
        } else if cfg!(target_arch = "x86_64") {
            Some("x86_64-apple-darwin")
        } else {
            None
        }
    } else if cfg!(target_os = "linux") {
        match (cfg!(target_arch = "x86_64"), cfg!(target_arch = "aarch64")) {
            (true, _) if cfg!(target_env = "musl") => Some("x86_64-unknown-linux-musl"),
            (true, _) => Some("x86_64-unknown-linux-gnu"),
            (_, true) if cfg!(target_env = "gnu") => Some("aarch64-unknown-linux-gnu"),
            _ => None,
        }
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else {
        None
    }
}

/// Whether this process is an Intel build translated by Rosetta.
#[cfg(target_os = "macos")]
fn rosetta() -> bool {
    let mut on: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>();
    // SAFETY: the name is NUL-terminated and `on`/`len` describe a valid c_int buffer.
    let r = unsafe {
        libc::sysctlbyname(
            c"sysctl.proc_translated".as_ptr(),
            (&raw mut on).cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    r == 0 && on == 1
}

#[cfg(not(target_os = "macos"))]
fn rosetta() -> bool {
    false
}

/// The programs an update replaces in `dir`: `low`, and `low-app` when it is there.
pub fn programs(dir: &Path) -> Vec<&'static str> {
    let app = format!("low-app{}", std::env::consts::EXE_SUFFIX);
    if dir.join(app).is_file() {
        vec!["low", "low-app"]
    } else {
        vec!["low"]
    }
}

/// The release archive's name: `low-lite-<tag>-<target>.tar.gz`, `low-…` with the app.
pub fn archive_name(tag: &str, target: &str, app: bool) -> String {
    let name = if app { "low" } else { "low-lite" };
    let ext = if target.contains("windows") {
        "zip"
    } else {
        "tar.gz"
    };
    format!("{name}-{tag}-{target}.{ext}")
}

/// The machine part of a Linux installer's name (`x86_64`, `aarch64`).
pub fn linux_arch(target: &str) -> &str {
    target.split('-').next().unwrap_or(target)
}

/// The AppImage's name: `LOW-<tag>-linux-<arch>.AppImage`.
pub fn appimage_name(tag: &str, target: &str) -> String {
    format!("LOW-{tag}-linux-{}.AppImage", linux_arch(target))
}

/// The Debian package's name: `LOW-<tag>-linux-<arch>.deb`.
pub fn deb_name(tag: &str, target: &str) -> String {
    format!("LOW-{tag}-linux-{}.deb", linux_arch(target))
}

/// The Mac app's disk image: `LOW-<tag>-macos-universal.dmg`.
pub fn dmg_name(tag: &str) -> String {
    format!("LOW-{}-macos-universal.dmg", tag.replace('/', "-"))
}

/// The SHA-256 that `SHA256SUMS` (`sha256sum`'s `<hex>  <name>` or `<hex> *<name>` lines)
/// lists for `name`, in lower case.
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim_end().split_once(char::is_whitespace)?;
        let file = file.trim_start();
        let file = file.strip_prefix('*').unwrap_or(file);
        let file = file.strip_prefix("./").unwrap_or(file);
        (file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

/// Bytes as lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_named_as_the_release_workflow_names_them() {
        assert_eq!(
            archive_name("v0.2.0", "aarch64-apple-darwin", false),
            "low-lite-v0.2.0-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(
            archive_name("v0.2.0", "x86_64-unknown-linux-gnu", true),
            "low-v0.2.0-x86_64-unknown-linux-gnu.tar.gz"
        );
        assert_eq!(
            archive_name("v0.2.0", "x86_64-pc-windows-msvc", false),
            "low-lite-v0.2.0-x86_64-pc-windows-msvc.zip"
        );
        assert_eq!(
            appimage_name("v0.2.0", "aarch64-unknown-linux-gnu"),
            "LOW-v0.2.0-linux-aarch64.AppImage"
        );
        assert_eq!(
            deb_name("v0.2.0", "x86_64-unknown-linux-musl"),
            "LOW-v0.2.0-linux-x86_64.deb"
        );
        assert_eq!(dmg_name("v0.2.0"), "LOW-v0.2.0-macos-universal.dmg");
        assert!(target().is_some(), "LOW is built where it has releases");
    }

    #[test]
    fn sha256sums_lines_are_read_as_sha256sum_writes_them() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let sums = format!("{a}  low-lite-v1-x.tar.gz\n{b} *low-v1-x.tar.gz\nbad  SHA256SUMS\n");
        assert_eq!(sum_for(&sums, "low-lite-v1-x.tar.gz"), Some(a));
        assert_eq!(sum_for(&sums, "low-v1-x.tar.gz"), Some("b".repeat(64)));
        assert_eq!(sum_for(&sums, "SHA256SUMS"), None);
        assert_eq!(sum_for(&sums, "low-lite-v1-y.tar.gz"), None);
    }
}
