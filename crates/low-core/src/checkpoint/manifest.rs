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
use std::io::{self, Write};
use std::path::{Component, Path};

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
/// scan then keeps every file again, which is safe). What a command could have written
/// there is not acted on: a path that leaves the project's folder is dropped, and a
/// content hash that is not one is forgotten (the file counts as not kept).
pub fn load(path: &Path) -> Manifest {
    let mut m: Manifest = std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    m.files.retain(|rel, _| inside(rel));
    for e in m.files.values_mut() {
        if e.sha.as_deref().is_some_and(|h| !is_hash(h)) {
            e.sha = None;
        }
    }
    m.dirs.retain(|rel, _| inside(rel));
    m.meta.made.retain(|rel| inside(rel));
    m
}

/// A path from the project's folder that stays in it: relative, without `..`.
fn inside(rel: &str) -> bool {
    !rel.is_empty()
        && Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// A sha256 in hex, as the pool names its files.
fn is_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Write the manifest's parts to `path`, by a temporary name and a rename. The temporary
/// file is always a new one: whatever is at its name (a link a command put there) is
/// removed, never written through.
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
    let _ = std::fs::remove_file(&part);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)?;
    f.write_all(&bytes)?;
    drop(f);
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
                sha: Some("ab".repeat(32)),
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

    /// A manifest a command wrote: paths out of the project and hashes that are not one
    /// are not acted on.
    #[test]
    fn what_leaves_the_project_is_dropped_on_load() {
        let d = crate::tools::testutil::tempdir("manifest-out");
        let p = d.join("manifest.json");
        let sha = "cd".repeat(32);
        let json = serde_json::json!({
            "files": {
                "src/a.rs": {"size": 1, "mtime": 1, "sha": sha},
                "../outside.txt": {"size": 1, "mtime": 1, "sha": sha},
                "/etc/hosts": {"size": 1, "mtime": 1},
                "src/b.rs": {"size": 1, "mtime": 1, "sha": "../../../etc/passwd"},
            },
            "dirs": {"src": null, "../up": "b1", "/tmp": "b1"},
            "meta": {"made": ["src/new", "../../away", "/var"]},
        });
        std::fs::write(&p, json.to_string()).unwrap();
        let m = load(&p);
        assert_eq!(m.files.keys().collect::<Vec<_>>(), ["src/a.rs", "src/b.rs"]);
        assert_eq!(m.files["src/a.rs"].sha.as_deref(), Some(sha.as_str()));
        assert_eq!(m.files["src/b.rs"].sha, None, "not a hash: not kept");
        assert_eq!(m.dirs.keys().collect::<Vec<_>>(), ["src"]);
        assert_eq!(m.meta.made.iter().collect::<Vec<_>>(), ["src/new"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The temporary file is a new one: a link put at its name is not written through.
    #[cfg(unix)]
    #[test]
    fn a_link_at_the_temporary_name_is_not_followed() {
        let d = crate::tools::testutil::tempdir("manifest-link");
        let outside = d.join("outside.txt");
        std::fs::write(&outside, "SECRET").unwrap();
        let p = d.join("s/manifest.json");
        std::fs::create_dir_all(d.join("s")).unwrap();
        std::os::unix::fs::symlink(&outside, d.join("s/manifest.json.part")).unwrap();
        let m = Manifest::default();
        save(&p, &m.files, &m.dirs, &m.meta).unwrap();
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "SECRET");
        assert_eq!(load(&p), m);
        assert!(std::fs::symlink_metadata(&p).unwrap().file_type().is_file());
        let _ = std::fs::remove_dir_all(&d);
    }
}
