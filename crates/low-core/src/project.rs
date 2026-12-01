//! Projects: the folders the user works in, listed in `<state>/projects.toml`.
//!
//! Folders used from the terminal before the app existed are found from their saved
//! sessions ([`Projects::discover`]), so they appear in the app's sidebar too.
//!
//! Whether a project is trusted comes from `trust.toml` ([`crate::trust`]), not from this
//! file: `Project::trusted` and `Project::trust_pending` are filled in from it.

use crate::config::Paths;
use crate::session::index::SessionIndex;
use crate::trust::{self, Trust};
use low_types::{Project, ProjectFlags, ProjectId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// A stable id for a folder (the first 12 hex digits of a hash of its path).
pub fn project_id(path: &Path) -> ProjectId {
    let digest = Sha256::digest(path.to_string_lossy().as_bytes());
    ProjectId(digest.iter().take(6).map(|b| format!("{b:02x}")).collect())
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    project: Vec<Project>,
}

pub struct Projects {
    file: PathBuf,
    list: Vec<Project>,
    trust: Trust,
    paths: Paths,
    /// `trust.toml` as it was when read: its modification time and size.
    trust_version: Option<(std::time::SystemTime, u64)>,
}

/// `p.trusted` and `p.trust_pending` as `trust.toml` and the folder say, and `p.missing`
/// as the disk does.
fn with_trust(trust: &Trust, p: &mut Project) {
    p.trusted = trust.decision(&p.path) == Some(true);
    p.trust_pending = trust::is_pending(trust, &p.path);
    p.missing = !p.path.is_dir();
}

/// A file's modification time and size, to see that it changed.
fn version_of(file: &Path) -> Option<(std::time::SystemTime, u64)> {
    let md = std::fs::metadata(file).ok()?;
    Some((md.modified().ok()?, md.len()))
}

impl Projects {
    /// Read `projects.toml` and `trust.toml`. When there is no `trust.toml` yet, the
    /// projects `projects.toml` marks `trusted = true` are copied into it, once.
    pub fn load(paths: &Paths) -> Self {
        let file = paths.state.join("projects.toml");
        let mut list = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| toml::from_str::<File>(&t).ok())
            .map(|f| f.project)
            .unwrap_or_default();
        let mut trust = Trust::load(paths);
        let mut trust_version = version_of(trust.file());
        if !trust.exists() {
            let mut any = false;
            for p in list.iter().filter(|p| p.trusted) {
                any |= trust.record(&p.path, true);
            }
            if any && let Err(e) = trust.save() {
                tracing::warn!("cannot write {}: {e}", trust.file().display());
            }
            trust_version = version_of(trust.file());
        }
        for p in &mut list {
            with_trust(&trust, p);
        }
        Self {
            file,
            list,
            trust,
            paths: paths.clone(),
            trust_version,
        }
    }

    /// Read `trust.toml` again when another process (a terminal `low`) wrote an answer
    /// since, and look at each project's folder again (trust, waiting for trust, missing).
    /// Answers are written as they are given ([`Projects::save`]), so none is lost.
    pub fn refresh(&mut self) {
        let now = version_of(self.trust.file());
        if now != self.trust_version {
            self.trust = Trust::load(&self.paths);
            self.trust_version = now;
        }
        for p in &mut self.list {
            with_trust(&self.trust, p);
        }
    }

    /// Pinned first, then the most recently opened. Whether a folder waits for trust is
    /// looked at again, since its settings or commands may have appeared since.
    pub fn list(&self) -> Vec<Project> {
        let mut v = self.list.clone();
        for p in &mut v {
            with_trust(&self.trust, p);
        }
        v.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.last_opened.cmp(&a.last_opened))
                .then(a.name.cmp(&b.name))
        });
        v
    }

    pub fn get(&self, id: &ProjectId) -> Option<&Project> {
        self.list.iter().find(|p| &p.id == id)
    }

    /// Whether the user trusts the folder `dir` (`trust.toml`; listed as a project or
    /// not). An undecided folder is not trusted.
    pub fn trusted(&self, dir: &Path) -> bool {
        self.trust.decision(dir) == Some(true)
    }

    /// The answers in `trust.toml`.
    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    /// Add a folder (or find it if it is already there) and mark it opened now.
    pub fn add(&mut self, path: &Path) -> std::io::Result<Project> {
        let path = std::fs::canonicalize(path)?;
        if !path.is_dir() {
            return Err(std::io::Error::other(format!(
                "{} is not a folder",
                path.display()
            )));
        }
        let id = project_id(&path);
        // A project moved here ([`Projects::relocate`]) keeps the id of its old folder.
        if let Some(p) = self.list.iter_mut().find(|p| p.id == id || p.path == path) {
            p.last_opened = now_secs();
            with_trust(&self.trust, p);
            return Ok(p.clone());
        }
        let mut p = Project {
            scratch: false,
            id,
            name: display_name(&path),
            path,
            last_opened: now_secs(),
            pinned: false,
            trusted: false,
            trust_pending: false,
            missing: false,
        };
        with_trust(&self.trust, &mut p);
        self.list.push(p.clone());
        Ok(p)
    }

    pub fn touch(&mut self, id: &ProjectId) {
        if let Some(p) = self.list.iter_mut().find(|p| &p.id == id) {
            p.last_opened = now_secs();
        }
    }

    pub fn set_pinned(&mut self, id: &ProjectId, pinned: bool) {
        if let Some(p) = self.list.iter_mut().find(|p| &p.id == id) {
            p.pinned = pinned;
        }
    }

    /// Rename, pin or trust a project. `None` when there is no such project, else the
    /// project as it is now and whether anything changed. Names are kept on one line; an
    /// empty one goes back to the folder's name. A trust answer, "Don't trust" included,
    /// is recorded for [`Projects::save`] to write to `trust.toml`, so the folder is not
    /// asked about again.
    pub fn update(&mut self, id: &ProjectId, flags: &ProjectFlags) -> Option<(Project, bool)> {
        let p = self.list.iter_mut().find(|p| &p.id == id)?;
        with_trust(&self.trust, p);
        let before = p.clone();
        let mut answered = false;
        if let Some(pinned) = flags.pinned {
            p.pinned = pinned;
        }
        if let Some(scratch) = flags.scratch {
            p.scratch = scratch;
        }
        if let Some(trusted) = flags.trusted {
            answered = self.trust.record(&p.path, trusted);
            with_trust(&self.trust, p);
        }
        if let Some(name) = &flags.name {
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            p.name = if name.is_empty() {
                display_name(&p.path)
            } else {
                name
            };
        }
        Some((p.clone(), answered || *p != before))
    }

    /// Check that the project `id` can move to the folder `path`, and give that folder's
    /// real path. `Ok(None)`: it is there already.
    pub fn check_relocate(&self, id: &ProjectId, path: &Path) -> std::io::Result<Option<PathBuf>> {
        let Some(p) = self.get(id) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "unknown project",
            ));
        };
        let path = std::fs::canonicalize(path)?;
        if !path.is_dir() {
            return Err(std::io::Error::other(format!(
                "{} is not a folder",
                path.display()
            )));
        }
        if p.path == path {
            return Ok(None);
        }
        if let Some(other) = self.list.iter().find(|o| o.path == path) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} is already the project {}", path.display(), other.name),
            ));
        }
        Ok(Some(path))
    }

    /// Move the project `id` to the folder `path` (a real path, from
    /// [`Projects::check_relocate`]), keeping its id, pin and name (a name that was the
    /// old folder's becomes the new one's), and its trust answer when the new folder has
    /// none. Returns the project as it is now and its old folder. For
    /// [`Projects::save`] to write.
    pub fn relocate(&mut self, id: &ProjectId, path: PathBuf) -> Option<(Project, PathBuf)> {
        let p = self.list.iter_mut().find(|p| &p.id == id)?;
        let old = std::mem::replace(&mut p.path, path.clone());
        if p.name == display_name(&old) {
            p.name = display_name(&path);
        }
        if self.trust.decision(&path).is_none()
            && let Some(trusted) = self.trust.decision(&old)
        {
            self.trust.record(&path, trusted);
        }
        with_trust(&self.trust, p);
        Some((p.clone(), old))
    }

    pub fn remove(&mut self, id: &ProjectId) -> bool {
        let n = self.list.len();
        self.list.retain(|p| &p.id != id);
        self.list.len() != n
    }

    /// Add folders that have saved sessions (from the terminal, or an older version).
    /// Returns how many were added.
    pub fn discover(&mut self, paths: &Paths, index: &mut SessionIndex) -> usize {
        let Ok(rd) = std::fs::read_dir(paths.sessions_dir()) else {
            return 0;
        };
        let mut added = 0;
        for e in rd.flatten() {
            let dir = e.path();
            if !dir.is_dir() {
                continue;
            }
            let sessions = index.project(&dir);
            let Some(cwd) = index.cwd_of(&dir) else {
                continue;
            };
            let path = PathBuf::from(cwd);
            if !path.is_dir() || self.list.iter().any(|p| p.path == path) {
                continue;
            }
            let mut p = Project {
                scratch: false,
                id: project_id(&path),
                name: display_name(&path),
                last_opened: sessions.first().map(|s| s.updated).unwrap_or(0),
                path,
                pinned: false,
                trusted: false,
                trust_pending: false,
                missing: false,
            };
            with_trust(&self.trust, &mut p);
            self.list.push(p);
            added += 1;
        }
        added
    }

    /// Write `projects.toml`, and the trust answers given since it was read to
    /// `trust.toml`.
    pub fn save(&mut self) -> std::io::Result<()> {
        self.trust.save()?;
        self.trust_version = version_of(self.trust.file());
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string(&File {
            project: self.list.clone(),
        })
        .map_err(std::io::Error::other)?;
        let tmp = self.file.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> (PathBuf, Paths) {
        let home = std::env::temp_dir().join(format!("low-projects-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        (
            home,
            Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None),
        )
    }

    #[test]
    fn add_list_save_and_reload() {
        let (home, paths) = home("basic");
        let a = home.join("alpha");
        let b = home.join("beta");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mut p = Projects::load(&paths);
        let pa = p.add(&a).unwrap();
        let pb = p.add(&b).unwrap();
        assert_eq!(pa.name, "alpha");
        assert_ne!(pa.id, pb.id);
        // Adding again finds the same project.
        assert_eq!(p.add(&a).unwrap().id, pa.id);
        assert_eq!(p.list().len(), 2);
        p.set_pinned(&pb.id, true);
        assert_eq!(p.list()[0].id, pb.id, "pinned first");
        p.save().unwrap();

        let again = Projects::load(&paths);
        assert_eq!(again.list().len(), 2);
        assert!(again.get(&pb.id).unwrap().pinned);
        assert!(p.add(&home.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn updates_the_name_pin_and_trust() {
        let (home, paths) = home("update");
        let a = home.join("alpha");
        std::fs::create_dir_all(&a).unwrap();
        let mut p = Projects::load(&paths);
        let pa = p.add(&a).unwrap();
        let flags = ProjectFlags {
            scratch: None,
            pinned: Some(true),
            trusted: Some(true),
            name: Some("  Alpha\n  app ".into()),
        };
        let (now, changed) = p.update(&pa.id, &flags).unwrap();
        assert!(changed && now.pinned && now.trusted);
        assert_eq!(now.name, "Alpha app", "kept on one line");
        assert!(!p.update(&pa.id, &flags).unwrap().1, "nothing new");
        let reset = ProjectFlags {
            name: Some(" ".into()),
            ..Default::default()
        };
        let (now, _) = p.update(&pa.id, &reset).unwrap();
        assert_eq!(now.name, "alpha", "the folder's name again");
        assert!(now.pinned && now.trusted, "fields left out stay");
        assert!(p.update(&ProjectId("missing".into()), &flags).is_none());
        // Trust is looked up by folder, however the path is written.
        assert!(p.trusted(&a) && p.trusted(&a.join("..").join("alpha")));
        assert!(!p.trusted(&home) && !p.trusted(&home.join("beta")));
        let distrust = ProjectFlags {
            trusted: Some(false),
            ..Default::default()
        };
        p.update(&pa.id, &distrust).unwrap();
        assert!(!p.trusted(&a));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn discovers_folders_with_saved_sessions() {
        let (home, paths) = home("discover");
        let work = home.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let work = std::fs::canonicalize(&work).unwrap();
        let dir = paths.sessions_dir().join(crate::engine::project_key(&work));
        std::fs::create_dir_all(&dir).unwrap();
        let mut log = crate::session::SessionLog::open(&dir.join("s1.jsonl")).unwrap();
        log.write(&crate::session::Record::Session {
            forked_from: None,
            profile: None,
            v: 1,
            id: low_types::SessionId("s1".into()),
            cwd: work.display().to_string(),
            created: "2026-11-27 10:00".into(),
            model: "mock/m".into(),
            low: "0.1.0".into(),
        });
        log.write(&crate::session::Record::Shell {
            command: "ls".into(),
        });
        let mut index = SessionIndex::open(&paths);
        let mut p = Projects::load(&paths);
        assert_eq!(p.discover(&paths, &mut index), 1);
        assert_eq!(p.list()[0].path, work);
        assert_eq!(p.discover(&paths, &mut index), 0, "only once");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn trust_comes_from_trust_toml_and_projects_toml_is_copied_once() {
        let (home, paths) = home("migrate");
        let a = home.join("alpha");
        let b = home.join("beta");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mut p = Projects::load(&paths);
        let pa = p.add(&a).unwrap();
        p.add(&b).unwrap();
        p.save().unwrap();
        assert!(!paths.trust_file().exists(), "nothing to record yet");
        // Before trust.toml: `trusted = true` in projects.toml.
        let file = paths.state.join("projects.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        let mut doc: toml::Table = toml::from_str(&text).unwrap();
        for t in doc["project"].as_array_mut().unwrap() {
            let t = t.as_table_mut().unwrap();
            let mine = t["id"].as_str() == Some(pa.id.0.as_str());
            t.insert("trusted".into(), mine.into());
        }
        std::fs::write(&file, toml::to_string(&doc).unwrap()).unwrap();

        let mut p = Projects::load(&paths);
        assert!(p.trusted(&a) && !p.trusted(&b));
        assert_eq!(Trust::load(&paths).decision(&a), Some(true), "copied over");
        // From now on trust.toml decides; projects.toml's flag is not read again.
        let distrust = ProjectFlags {
            trusted: Some(false),
            ..Default::default()
        };
        p.update(&pa.id, &distrust).unwrap();
        p.save().unwrap();
        std::fs::write(&file, toml::to_string(&doc).unwrap()).unwrap();
        let p = Projects::load(&paths);
        assert!(!p.trusted(&a) && !p.get(&pa.id).unwrap().trusted);
        assert_eq!(Trust::load(&paths).decision(&a), Some(false));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_folder_with_its_own_settings_waits_for_an_answer() {
        let (home, paths) = home("pending");
        let w = home.join("website");
        std::fs::create_dir_all(w.join(".low")).unwrap();
        let mut p = Projects::load(&paths);
        let pw = p.add(&w).unwrap();
        assert!(!pw.trust_pending, "nothing to trust");
        std::fs::write(w.join(".low/settings.toml"), "[permissions]\n").unwrap();
        // Looked at again when listed and when added again.
        assert!(p.list()[0].trust_pending);
        let pw = p.add(&w).unwrap();
        assert!(pw.trust_pending && !pw.trusted);
        // "Don't trust" is an answer: recorded, so it is not asked again.
        let no = ProjectFlags {
            trusted: Some(false),
            ..Default::default()
        };
        let (now, changed) = p.update(&pw.id, &no).unwrap();
        assert!(changed && !now.trust_pending && !now.trusted);
        p.save().unwrap();
        let again = Projects::load(&paths);
        assert!(!again.list()[0].trust_pending);
        assert_eq!(again.trust().decision(&w), Some(false));
        // Trusting it later.
        let mut again = again;
        let yes = ProjectFlags {
            trusted: Some(true),
            ..Default::default()
        };
        let (now, changed) = again.update(&pw.id, &yes).unwrap();
        assert!(changed && now.trusted && !now.trust_pending);
        assert!(
            !again.update(&pw.id, &yes).unwrap().1,
            "the same answer again"
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}
