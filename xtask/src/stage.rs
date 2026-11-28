//! Laying out a package's files before a packaging tool (`dpkg-deb`, `appimagetool`,
//! `makensis`) turns them into one file. Each package is a list of [`Entry`]s, so the
//! tests can check what goes where without building anything.

use crate::fsx::{copy, create_dir, read_text, set_executable, write};
use std::path::{Path, PathBuf};

/// One file of a package.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    /// Where it goes, relative to the package root, with `/` between parts.
    pub path: String,
    pub data: Data,
    /// Mode 0755 instead of 0644 (on Unix).
    pub executable: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Data {
    /// A file on disk, copied.
    File(PathBuf),
    Bytes(Vec<u8>),
}

impl Entry {
    pub fn file(path: impl Into<String>, from: PathBuf, executable: bool) -> Entry {
        Entry {
            path: path.into(),
            data: Data::File(from),
            executable,
        }
    }

    pub fn bytes(path: impl Into<String>, data: impl Into<Vec<u8>>) -> Entry {
        Entry {
            path: path.into(),
            data: Data::Bytes(data.into()),
            executable: false,
        }
    }

    pub fn script(path: impl Into<String>, text: &str) -> Entry {
        Entry {
            path: path.into(),
            data: Data::Bytes(text.as_bytes().to_vec()),
            executable: true,
        }
    }
}

/// Write `entries` under `root` and return the bytes written.
pub fn write_tree(root: &Path, entries: &[Entry]) -> Result<u64, String> {
    create_dir(root)?;
    let mut total = 0;
    for e in entries {
        let to = root.join(&e.path);
        match &e.data {
            Data::File(from) => copy(from, &to)?,
            Data::Bytes(bytes) => write(&to, bytes)?,
        }
        set_mode(&to, e.executable)?;
        total += std::fs::metadata(&to).map(|m| m.len()).unwrap_or(0);
    }
    Ok(total)
}

#[cfg(unix)]
fn set_mode(path: &Path, executable: bool) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    if executable {
        return set_executable(path);
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644))
        .map_err(|e| format!("cannot set the mode of {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_mode(path: &Path, executable: bool) -> Result<(), String> {
    if executable {
        set_executable(path)?;
    }
    Ok(())
}

/// The two licence texts, from the repository root.
pub struct Licences {
    pub mit: String,
    pub apache: String,
}

impl Licences {
    pub fn read(root: &Path) -> Result<Licences, String> {
        Ok(Licences {
            mit: read_text(&root.join("LICENSE-MIT"))?,
            apache: read_text(&root.join("LICENSE-APACHE"))?,
        })
    }

    /// Both texts in one file, for an installer's licence page.
    pub fn combined(&self) -> String {
        format!(
            "LOW is dual-licensed under either the MIT licence or the Apache License, \
             Version 2.0, at your option.\n\n\
             ================================ MIT ================================\n\n{}\n\n\
             ============================= Apache-2.0 =============================\n\n{}",
            self.mit.trim_end(),
            self.apache.trim_end()
        )
    }
}

/// The binaries a package needs, which must be built first.
pub fn binaries(bin_dir: &Path, exe: &str) -> Result<(PathBuf, PathBuf), String> {
    let low = bin_dir.join(format!("low{exe}"));
    let app = bin_dir.join(format!("low-app{exe}"));
    for path in [&low, &app] {
        if !path.is_file() {
            return Err(format!(
                "no {} yet: build both programs first, e.g. `cargo build --release -p low -p \
                 low-app`, and pass the folder with --bin-dir",
                path.display()
            ));
        }
    }
    Ok((low, app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_is_written_with_its_modes() {
        let dir = std::env::temp_dir().join(format!("xtask-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source");
        std::fs::write(&source, b"binary").unwrap();
        let root = dir.join("root");
        let entries = [
            Entry::file("usr/bin/tool", source.clone(), true),
            Entry::bytes("usr/share/doc/x/readme", "words"),
            Entry::script("AppRun", "#!/bin/sh\n"),
        ];
        assert_eq!(write_tree(&root, &entries).unwrap(), 6 + 5 + 10);
        assert_eq!(std::fs::read(root.join("usr/bin/tool")).unwrap(), b"binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &str| {
                std::fs::metadata(root.join(p))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777
            };
            assert_eq!(mode("usr/bin/tool"), 0o755);
            assert_eq!(mode("AppRun"), 0o755);
            assert_eq!(mode("usr/share/doc/x/readme"), 0o644);
        }
        // Missing binaries say how to build them.
        let err = binaries(&dir, "").unwrap_err();
        assert!(
            err.contains("cargo build --release -p low -p low-app"),
            "{err}"
        );
        std::fs::write(dir.join("low"), b"").unwrap();
        std::fs::write(dir.join("low-app"), b"").unwrap();
        assert_eq!(
            binaries(&dir, "").unwrap(),
            (dir.join("low"), dir.join("low-app"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn both_licences_go_in_one_text() {
        let l = Licences {
            mit: "MIT text\n".into(),
            apache: "Apache text\n".into(),
        };
        let text = l.combined();
        assert!(text.contains("at your option"));
        assert!(text.find("MIT text").unwrap() < text.find("Apache text").unwrap());
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let real = Licences::read(repo).unwrap();
        assert!(real.mit.contains("MIT") && real.apache.contains("Apache License"));
    }
}
