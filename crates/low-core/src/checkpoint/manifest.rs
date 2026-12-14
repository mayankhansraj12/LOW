//! The manifest (plan-windows-shell 2.4): what the last scan found in the project, kept in
//! memory and in `<session>/manifest.json`, so a resumed session goes on from it.
//!
//! For each file: its size, modification and change time, mode, link target, and the
//! sha256 of its content when LOW holds a copy. Beside them, what the rewind and Review
//! ask of the commands: which call ids changed files, which made folders, which moved
//! git's HEAD, and where each user message was among those moves.

use super::scan::Stat;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

/// One file or link, as the last scan found it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub size: u64,
    pub mtime: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ctime: i64,
    #[serde(default, skip_serializing_if = "is_zero_u")]
    pub ino: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
    /// A symbolic link, to this target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// sha256 of its content (of its target, for a link) in the snapshots. `None`: not kept
    /// (too large, or it could not be read).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    /// Modified within two seconds of the scan that found it: read again next time, as a
    /// change in the same second may leave its stat as it was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub racy: bool,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

fn is_zero_u(n: &u64) -> bool {
    *n == 0
}

impl Entry {
    /// Its stat says it is as it was.
    pub fn same_stat(&self, s: &Stat) -> bool {
        self.size == s.size
            && self.mtime == s.mtime
            && self.ctime == s.ctime
            && self.ino == s.ino
            && self.mode == s.mode
            && self.link.as_deref() == s.link.as_deref().and_then(Path::to_str)
    }

    /// Its content was not kept.
    pub fn unkept(&self) -> bool {
        self.link.is_none() && self.sha.is_none()
    }

    /// What `other`, found later for the same path, changed: content, link target or mode.
    /// A file whose content was not kept counts as changed when its stat did.
    pub fn changed_to(&self, other: &Entry) -> bool {
        if self.link != other.link || self.mode != other.mode {
            return true;
        }
        match (&self.sha, &other.sha) {
            (Some(a), Some(b)) => a != b,
            _ => {
                self.size != other.size
                    || self.mtime != other.mtime
                    || self.ctime != other.ctime
                    || self.ino != other.ino
            }
        }
    }
}

/// The session's manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Files and links by their path from the project's folder.
    #[serde(default)]
    pub files: BTreeMap<String, Entry>,
    /// Folders, with the command that made each (`None`: there before a command ran).
    #[serde(default)]
    pub dirs: BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub meta: Meta,
}

/// What the rewind and Review ask while a scan may be running, kept apart from the files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    /// The call ids of commands that changed files.
    #[serde(default)]
    pub commands: BTreeSet<String>,
    /// Folders commands made, by their path from the project's folder.
    #[serde(default)]
    pub made: BTreeSet<String>,
    /// The call ids of commands that moved git's HEAD (a commit, a checkout), in order.
    #[serde(default)]
    pub moved: Vec<String>,
    /// For each user message (its item id), how many of `moved` came before it.
    #[serde(default)]
    pub marks: BTreeMap<u64, usize>,
}

/// The manifest in `path`; an empty one when there is none or it does not parse (the next
/// scan then keeps every file again, which is safe).
pub fn load(path: &Path) -> Manifest {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Write the manifest's parts to `path`, by a temporary name and a rename.
pub fn save(
    path: &Path,
    files: &BTreeMap<String, Entry>,
    dirs: &BTreeMap<String, Option<String>>,
    meta: &Meta,
) -> io::Result<()> {
    #[derive(Serialize)]
    struct Parts<'a> {
        files: &'a BTreeMap<String, Entry>,
        dirs: &'a BTreeMap<String, Option<String>>,
        meta: &'a Meta,
    }
    let bytes = serde_json::to_vec(&Parts { files, dirs, meta }).map_err(io::Error::other)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("json.part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_round_trips_and_a_bad_one_is_empty() {
        let d = crate::tools::testutil::tempdir("manifest");
        let mut m = Manifest::default();
        m.files.insert(
            "a.txt".into(),
            Entry {
                size: 3,
                mtime: 5,
                mode: Some(0o644),
                sha: Some("ab".into()),
                ..Entry::default()
            },
        );
        m.dirs.insert("src".into(), Some("b1".into()));
        m.meta.commands.insert("b1".into());
        m.meta.marks.insert(7, 0);
        let p = d.join("s/manifest.json");
        save(&p, &m.files, &m.dirs, &m.meta).unwrap();
        assert_eq!(load(&p), m);
        std::fs::write(&p, "{not json").unwrap();
        assert_eq!(load(&p), Manifest::default());
        let _ = std::fs::remove_dir_all(&d);
    }
}
