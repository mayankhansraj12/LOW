//! Canonical paths as people write them.
//!
//! On Windows, `std::fs::canonicalize` answers with a verbatim path (`\\?\C:\work\app`,
//! `\\?\UNC\server\share\app`), which few programs take, no one writes, and which never
//! equals the same folder written plainly. [`canonicalize`] gives the plain form whenever
//! it names the same file, and the verbatim form only when it must (a path too long for
//! the plain form, or a name the plain form would read differently). Elsewhere it is
//! `std::fs::canonicalize`.

use std::io;
use std::path::{Path, PathBuf};

/// `std::fs::canonicalize`, without Windows' verbatim prefix where it is not needed.
/// Every canonical path LOW shows, stores, sends or compares comes from here.
pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    let real = std::fs::canonicalize(path)?;
    if cfg!(windows)
        && let Some(plain) = real.to_str().and_then(plain_form)
    {
        return Ok(PathBuf::from(plain));
    }
    Ok(real)
}

/// The plain form of a verbatim Windows path, when it names the same file: `\\?\C:\x` is
/// `C:\x`, `\\?\UNC\server\share\x` is `\\server\share\x`. `None` for any other path,
/// and for one whose plain form would be too long or read differently.
pub fn plain_form(verbatim: &str) -> Option<String> {
    let rest = verbatim.strip_prefix(r"\\?\")?;
    let (plain, tail) = if let Some(unc) = rest.strip_prefix(r"UNC\") {
        (format!(r"\\{unc}"), unc)
    } else {
        let bytes = rest.as_bytes();
        let drive = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\';
        if !drive {
            return None;
        }
        (rest.to_string(), &rest[3..])
    };
    // MAX_PATH, with room for its terminating NUL.
    if plain.len() >= 260 {
        return None;
    }
    tail.split('\\')
        .all(|part| (part.is_empty() && tail.is_empty()) || plain_name(part))
        .then_some(plain)
}

/// A file name that means the same with and without the verbatim prefix.
fn plain_name(name: &str) -> bool {
    const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if name.ends_with(['.', ' ']) {
        return false;
    }
    if name
        .chars()
        .any(|c| c < ' ' || matches!(c, '<' | '>' | ':' | '"' | '/' | '|' | '?' | '*'))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    let numbered = (upper.starts_with("COM") || upper.starts_with("LPT"))
        && upper.len() == 4
        && upper.as_bytes()[3].is_ascii_digit();
    !(RESERVED.contains(&upper.as_str()) || numbered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verbatim_path_is_written_plainly_when_it_means_the_same() {
        assert_eq!(
            plain_form(r"\\?\D:\a\LOW\LOW\crates\low").as_deref(),
            Some(r"D:\a\LOW\LOW\crates\low")
        );
        assert_eq!(plain_form(r"\\?\C:\").as_deref(), Some(r"C:\"));
        assert_eq!(
            plain_form(r"\\?\UNC\server\share\x").as_deref(),
            Some(r"\\server\share\x")
        );
        assert_eq!(plain_form(r"C:\x"), None, "already plain");
        assert_eq!(plain_form("/tmp/x"), None);
        assert_eq!(plain_form(r"\\?\Volume{1234}\x"), None, "no drive");
        assert_eq!(plain_form(r"\\?\C:\x\con"), None, "a device name");
        assert_eq!(plain_form(r"\\?\C:\x\COM1.txt"), None, "a device name");
        assert_eq!(plain_form(r"\\?\C:\x\trailing."), None);
        assert_eq!(plain_form(r"\\?\C:\x\a:b"), None);
        assert_eq!(plain_form(r"\\?\C:\x\..\y"), None);
        let long = format!(r"\\?\C:\{}", "a".repeat(300));
        assert_eq!(plain_form(&long), None, "too long for the plain form");
        assert!(plain_form(r"\\?\C:\x\console\COM10").is_some());
    }

    #[test]
    fn canonicalize_names_an_existing_file_absolutely() {
        let dir = std::env::temp_dir();
        let got = canonicalize(&dir).unwrap();
        assert!(got.is_absolute());
        assert!(!got.to_string_lossy().starts_with(r"\\?\"));
        assert_eq!(canonicalize(&got).unwrap(), got);
        assert!(canonicalize(dir.join("low-no-such-file-here")).is_err());
    }
}
