//! The walk of a project (plan-windows-shell 2.4): every file and symbolic link the ignore
//! files leave in, with what its stat says, within the bounds of `[rewind]`.
//!
//! - `.gitignore`, `.git/info/exclude` and `.lowignore` are honoured, in a folder that is
//!   not a repository too; hidden files are included; `.git` is skipped; links are never
//!   followed.
//! - A project with no `.gitignore` or `.lowignore` at its root also skips the folders that
//!   are build output or packages almost everywhere ([`EXTRA_SKIPS`]).
//! - LOW's own folders inside the project (a `LOW_HOME` there) are never walked.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Folders skipped in a project without ignore files.
pub const EXTRA_SKIPS: &[&str] = &[
    "node_modules",
    "target",
    ".venv",
    "venv",
    "__pycache__",
    ".tox",
    ".gradle",
    ".next",
    "dist",
];

/// What a file's stat says, enough to tell it changed without reading it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stat {
    pub size: u64,
    /// Modified, in nanoseconds from 1970.
    pub mtime: i64,
    /// Changed (Unix: content, mode or links), in nanoseconds from 1970; 0 on Windows.
    pub ctime: i64,
    /// The file's number on its disk (Unix); 0 on Windows.
    pub ino: u64,
    /// Permission bits (Unix).
    pub mode: Option<u32>,
    /// A symbolic link, to this target.
    pub link: Option<PathBuf>,
}

/// One walk: files and links by their path from the project's folder, and the folders.
#[derive(Debug)]
pub struct Walk {
    pub files: Vec<(String, Stat)>,
    pub dirs: Vec<String>,
    /// When the walk began: a file modified within two seconds of it is read again next
    /// time whatever its stat says.
    pub started: SystemTime,
}

/// Why a walk stopped before its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// More files than `max_files`.
    TooMany,
    /// It took longer than `max_scan_ms`.
    TooSlow,
}

/// Walk `root`, leaving out the folders in `skip`. Stops at more than `max_files` files and
/// links, or at `max_ms`.
pub fn walk(root: &Path, skip: &[PathBuf], max_files: u64, max_ms: u64) -> Result<Walk, Stop> {
    let started = SystemTime::now();
    let clock = Instant::now();
    let limit = Duration::from_millis(max_ms);
    let extra = !root.join(".gitignore").exists() && !root.join(".lowignore").exists();
    let skip = skip.to_vec();
    let mut b = ignore::WalkBuilder::new(root);
    b.hidden(false)
        .ignore(false)
        .git_ignore(true)
        .git_exclude(true)
        .git_global(false)
        .require_git(false)
        .follow_links(false)
        .add_custom_ignore_filename(".lowignore")
        .filter_entry(move |e| {
            let name = e.file_name();
            if name == ".git" {
                return false;
            }
            if e.file_type().is_some_and(|t| t.is_dir()) {
                if extra && EXTRA_SKIPS.iter().any(|s| name == *s) {
                    return false;
                }
                if skip.iter().any(|s| e.path() == s) {
                    return false;
                }
            }
            true
        });
    let mut out = Walk {
        files: Vec::new(),
        dirs: Vec::new(),
        started,
    };
    let mut count = 0u64;
    for entry in b.build() {
        if clock.elapsed() >= limit {
            return Err(Stop::TooSlow);
        }
        let Ok(entry) = entry else {
            continue;
        };
        if entry.depth() == 0 {
            continue;
        }
        // A name that is not Unicode cannot go in the manifest: it is left out.
        let Some(rel) = entry
            .path()
            .strip_prefix(root)
            .ok()
            .and_then(|r| r.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        let Some(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            out.dirs.push(rel);
            continue;
        }
        if !kind.is_file() && !kind.is_symlink() {
            continue;
        }
        count += 1;
        if count > max_files {
            return Err(Stop::TooMany);
        }
        // Not followed: a link's own.
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let mut stat = stat_of(&meta);
        if kind.is_symlink() {
            stat.link = Some(std::fs::read_link(entry.path()).unwrap_or_default());
        }
        out.files.push((rel, stat));
    }
    if clock.elapsed() >= limit {
        return Err(Stop::TooSlow);
    }
    Ok(out)
}

/// The stat of a file or link (not followed).
pub fn stat_of(meta: &std::fs::Metadata) -> Stat {
    let mtime = meta.modified().map(nanos).unwrap_or(0);
    #[cfg(unix)]
    let (ctime, ino, mode) = {
        use std::os::unix::fs::MetadataExt;
        (
            meta.ctime()
                .saturating_mul(1_000_000_000)
                .saturating_add(meta.ctime_nsec()),
            meta.ino(),
            Some(meta.mode() & 0o7777),
        )
    };
    #[cfg(not(unix))]
    let (ctime, ino, mode) = (0, 0, None);
    Stat {
        size: meta.len(),
        mtime,
        ctime,
        ino,
        mode,
        link: None,
    }
}

/// A time in nanoseconds from 1970 (negative before it).
pub fn nanos(t: SystemTime) -> i64 {
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_nanos()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_nanos()).unwrap_or(i64::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::tempdir;

    fn names(w: &Walk) -> Vec<&str> {
        let mut n: Vec<&str> = w.files.iter().map(|(p, _)| p.as_str()).collect();
        n.sort_unstable();
        n
    }

    #[test]
    fn ignore_files_hidden_files_and_the_extra_skips() {
        let d = tempdir("scan");
        std::fs::create_dir_all(d.join(".git/info")).unwrap();
        std::fs::write(d.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(d.join(".git/info/exclude"), "secret.txt\n").unwrap();
        std::fs::write(d.join(".gitignore"), "build/\n").unwrap();
        std::fs::write(d.join(".lowignore"), "*.log\n").unwrap();
        std::fs::create_dir_all(d.join("build")).unwrap();
        std::fs::write(d.join("build/out.o"), "o").unwrap();
        std::fs::create_dir_all(d.join("node_modules/x")).unwrap();
        std::fs::write(d.join("node_modules/x/i.js"), "js").unwrap();
        std::fs::write(d.join(".env.example"), "A=1").unwrap();
        std::fs::write(d.join("run.log"), "log").unwrap();
        std::fs::write(d.join("secret.txt"), "s").unwrap();
        std::fs::write(d.join("a.txt"), "a").unwrap();
        std::fs::create_dir_all(d.join("own")).unwrap();
        std::fs::write(d.join("own/state.json"), "{}").unwrap();
        let w = walk(&d, &[d.join("own")], 100, 60_000).unwrap();
        // With a .gitignore, node_modules is the project's business.
        assert_eq!(
            names(&w),
            [
                ".env.example",
                ".gitignore",
                ".lowignore",
                "a.txt",
                if cfg!(windows) {
                    "node_modules\\x\\i.js"
                } else {
                    "node_modules/x/i.js"
                }
            ]
        );
        assert!(w.dirs.iter().any(|d| d == "node_modules"));

        // No ignore file at the root: the extra skips apply.
        std::fs::remove_file(d.join(".gitignore")).unwrap();
        std::fs::remove_file(d.join(".lowignore")).unwrap();
        std::fs::create_dir_all(d.join("dist")).unwrap();
        std::fs::write(d.join("dist/b.js"), "b").unwrap();
        let w = walk(&d, &[d.join("own")], 100, 60_000).unwrap();
        let n = names(&w);
        assert!(
            !n.iter()
                .any(|p| p.contains("node_modules") || p.contains("dist"))
        );
        assert!(n.contains(&"run.log") && n.iter().any(|p| p.starts_with("build")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_bounds_stop_a_walk() {
        let d = tempdir("scan-bounds");
        for i in 0..5 {
            std::fs::write(d.join(format!("f{i}")), "x").unwrap();
        }
        assert_eq!(walk(&d, &[], 4, 60_000).unwrap_err(), Stop::TooMany);
        assert_eq!(walk(&d, &[], 5, 60_000).unwrap().files.len(), 5);
        assert_eq!(walk(&d, &[], 5, 0).unwrap_err(), Stop::TooSlow);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let d = tempdir("scan-links");
        let outside = tempdir("scan-outside");
        std::fs::write(outside.join("x.txt"), "x").unwrap();
        std::os::unix::fs::symlink(&outside, d.join("out")).unwrap();
        std::os::unix::fs::symlink("x.txt", d.join("l.txt")).unwrap();
        let w = walk(&d, &[], 100, 60_000).unwrap();
        assert_eq!(names(&w), ["l.txt", "out"]);
        let l = &w.files.iter().find(|(p, _)| p == "l.txt").unwrap().1;
        assert_eq!(l.link.as_deref(), Some(Path::new("x.txt")));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&outside);
    }
}
