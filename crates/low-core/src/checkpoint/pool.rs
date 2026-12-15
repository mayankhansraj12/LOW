//! The content pool (plan-windows-shell 2.4): `<state>/sessions/<project>/pool/<sha256>`
//! holds each content the scans keep once for the project, and a session's
//! `snapshots/<sha256>` is a hard link to it (a copy where links fail), so the snapshot
//! store [`crate::changes`] reads finds it as it finds an edit's.
//!
//! - The first copy of a file is a clone where the disk has them (`clonefile` on macOS,
//!   `FICLONE` on Linux), else the bytes read.
//! - A pool file with one link is in no session's snapshots: [`Pool::sweep`] deletes it
//!   (Unix; Windows keeps it, as its link count is not in the standard library).
//! - Files are opened with full sharing on Windows, so a file another program has open is
//!   still read where it allows it.

use crate::tools::hex;
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Files from this size are cloned where the disk can; smaller ones are only read.
const CLONE_FROM: u64 = 64 * 1024;

/// A pool file younger than this is never swept: another session may be linking it. Unix
/// only: Windows gives no link count to sweep by.
#[cfg(unix)]
const SWEEP_AFTER: std::time::Duration = std::time::Duration::from_secs(3600);

/// What [`Pool::keep`] did with a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// Its content, by sha256, is in the pool and in the session's snapshots.
    Hash(String),
    /// Larger than the bound: not kept. Its size.
    TooLarge(u64),
}

/// The pool of a project and the snapshots of one session.
#[derive(Debug)]
pub struct Pool {
    pub dir: PathBuf,
    pub snapshots: PathBuf,
    /// Clones failed once with "not supported": not tried again.
    no_clone: AtomicBool,
}

impl Pool {
    pub fn new(dir: PathBuf, snapshots: PathBuf) -> Pool {
        Pool {
            dir,
            snapshots,
            no_clone: AtomicBool::new(false),
        }
    }

    /// Keep `path`'s content, when it is at most `max` bytes. `size` is what its stat
    /// said: a small file is read, a larger one cloned where the disk can.
    pub fn keep(&self, path: &Path, size: u64, max: u64) -> io::Result<Kept> {
        std::fs::create_dir_all(&self.dir)?;
        let part = (size >= CLONE_FROM)
            .then(|| self.clone_part(path))
            .flatten();
        if let Some(part) = part {
            let read = read_at_most(&part, max);
            let bytes = match read {
                Ok(Some(b)) => b,
                Ok(None) => {
                    let _ = std::fs::remove_file(&part);
                    return Ok(Kept::TooLarge(size_of(path)));
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&part);
                    return Err(e);
                }
            };
            let hash = hex(&Sha256::digest(&bytes));
            let dest = self.dir.join(&hash);
            if dest.exists() || std::fs::rename(&part, &dest).is_err() {
                let _ = std::fs::remove_file(&part);
            }
            if !dest.exists() {
                write_new(&self.dir, &hash, &bytes)?;
            }
            self.link(&hash, &bytes)?;
            return Ok(Kept::Hash(hash));
        }
        match read_at_most(path, max)? {
            Some(bytes) => self.keep_bytes(&bytes).map(Kept::Hash),
            None => Ok(Kept::TooLarge(size_of(path))),
        }
    }

    /// Keep `bytes` (a link's target, or a file's content already read).
    pub fn keep_bytes(&self, bytes: &[u8]) -> io::Result<String> {
        let hash = hex(&Sha256::digest(bytes));
        if !self.dir.join(&hash).exists() {
            std::fs::create_dir_all(&self.dir)?;
            write_new(&self.dir, &hash, bytes)?;
        }
        self.link(&hash, bytes)?;
        Ok(hash)
    }

    /// `snapshots/<hash>` as a hard link to the pool's, else a copy of `bytes`.
    fn link(&self, hash: &str, bytes: &[u8]) -> io::Result<()> {
        let dest = self.snapshots.join(hash);
        if dest.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.snapshots)?;
        match std::fs::hard_link(self.dir.join(hash), &dest) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(_) => write_new(&self.snapshots, hash, bytes),
        }
    }

    /// A clone of `path` in the pool under a temporary name, where the disk has clones.
    fn clone_part(&self, path: &Path) -> Option<PathBuf> {
        if self.no_clone.load(Ordering::Relaxed) {
            return None;
        }
        let part = self.dir.join(part_name());
        match clone_file(path, &part) {
            Ok(()) => Some(part),
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                if unsupported(&e) {
                    self.no_clone.store(true, Ordering::Relaxed);
                }
                None
            }
        }
    }

    /// Delete pool files no session links to any more (one link), and parts left by a
    /// crash, older than an hour. Unix only.
    pub fn sweep(&self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let Ok(entries) = std::fs::read_dir(&self.dir) else {
                return;
            };
            for e in entries.flatten() {
                let Ok(meta) = e.metadata() else {
                    continue;
                };
                let old = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age >= SWEEP_AFTER);
                let part = e.file_name().to_string_lossy().ends_with(".part");
                if meta.is_file() && old && (part || meta.nlink() <= 1) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

/// A name for a file being written, unique across sessions.
fn part_name() -> String {
    format!("{}-{}.part", std::process::id(), fastrand::u64(..))
}

/// Write `bytes` as `dir/name`, by a temporary name and a rename so no partial file ever has
/// the real name.
fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let part = dir.join(part_name());
    std::fs::write(&part, bytes)?;
    match std::fs::rename(&part, dir.join(name)) {
        Ok(()) => Ok(()),
        Err(_) if dir.join(name).exists() => {
            let _ = std::fs::remove_file(&part);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

fn size_of(path: &Path) -> u64 {
    std::fs::symlink_metadata(path)
        .map(|m| m.len())
        .unwrap_or(0)
}

/// Open a file to read it, letting other programs read, write and delete it meanwhile.
pub fn open_shared(path: &Path) -> io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
        o.share_mode(0x1 | 0x2 | 0x4);
    }
    o.open(path)
}

/// A file's content, `None` when it is larger than `max` bytes.
pub fn read_at_most(path: &Path, max: u64) -> io::Result<Option<Vec<u8>>> {
    let f = open_shared(path)?;
    let mut bytes = Vec::new();
    f.take(max.saturating_add(1)).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= max).then_some(bytes))
}

/// A copy-on-write clone of `src` as `dst` (a new file).
#[cfg(target_os = "macos")]
fn clone_file(src: &Path, dst: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let s = CString::new(src.as_os_str().as_bytes()).map_err(io::Error::other)?;
    let d = CString::new(dst.as_os_str().as_bytes()).map_err(io::Error::other)?;
    // CLONE_NOFOLLOW: a link is cloned as a link, never what it points at.
    // SAFETY: both are NUL-terminated paths that live through the call.
    let r = unsafe { libc::clonefile(s.as_ptr(), d.as_ptr(), 0x0001) };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// A copy-on-write clone of `src` as `dst` (a new file).
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn clone_file(src: &Path, dst: &Path) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let from = std::fs::File::open(src)?;
    let to = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)?;
    // SAFETY: two open descriptors; FICLONE reads the second and writes the first.
    let r = unsafe { libc::ioctl(to.as_raw_fd(), libc::FICLONE, from.as_raw_fd()) };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
fn clone_file(_src: &Path, _dst: &Path) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

/// The disk or the system has no clones: no use trying again.
fn unsupported(e: &io::Error) -> bool {
    if e.kind() == io::ErrorKind::Unsupported {
        return true;
    }
    #[cfg(unix)]
    {
        // On Linux `ENOTSUP` and `EOPNOTSUPP` are one number; on macOS two.
        e.raw_os_error().is_some_and(|c| {
            [
                libc::ENOTSUP,
                libc::EOPNOTSUPP,
                libc::EXDEV,
                libc::EINVAL,
                libc::ENOTTY,
            ]
            .contains(&c)
        })
    }
    #[cfg(not(unix))]
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::tempdir;

    #[test]
    fn content_is_kept_once_and_linked_into_the_snapshots() {
        let d = tempdir("pool");
        let pool = Pool::new(d.join("pool"), d.join("s1/snapshots"));
        std::fs::write(d.join("a"), "same").unwrap();
        std::fs::write(d.join("b"), "same").unwrap();
        let Kept::Hash(h) = pool.keep(&d.join("a"), 4, 100).unwrap() else {
            panic!("kept")
        };
        assert_eq!(
            pool.keep(&d.join("b"), 4, 100).unwrap(),
            Kept::Hash(h.clone())
        );
        assert_eq!(
            std::fs::read(d.join("s1/snapshots").join(&h)).unwrap(),
            b"same"
        );
        assert_eq!(
            crate::changes::stored(&d.join("s1/snapshots"), Some(&h)).unwrap(),
            Some(b"same".to_vec())
        );
        let names: Vec<_> = std::fs::read_dir(d.join("pool"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names.len(), 1, "one copy, no parts left: {names:?}");
        assert_eq!(
            pool.keep(&d.join("a"), 4, 3).unwrap(),
            Kept::TooLarge(4),
            "larger than the bound"
        );
        // A large file goes by a clone where the disk has them, else by its bytes.
        let big = vec![7u8; 200 * 1024];
        std::fs::write(d.join("big"), &big).unwrap();
        let Kept::Hash(hb) = pool.keep(&d.join("big"), 200 * 1024, 1 << 20).unwrap() else {
            panic!("kept")
        };
        assert_eq!(std::fs::read(d.join("pool").join(&hb)).unwrap(), big);
        assert_eq!(
            pool.keep(&d.join("big"), 200 * 1024, 1024).unwrap(),
            Kept::TooLarge(200 * 1024)
        );
        let parts = std::fs::read_dir(d.join("pool"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
            .count();
        assert_eq!(parts, 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
