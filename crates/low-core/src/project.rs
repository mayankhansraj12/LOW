//! Projects: the folders the user works in, listed in `<state>/projects.toml`.
//!
//! Folders used from the terminal before the app existed are found from their saved
//! sessions ([`Projects::discover`]), so they appear in the app's sidebar too.

use crate::config::Paths;
use crate::session::index::SessionIndex;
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
}

impl Projects {
    pub fn load(paths: &Paths) -> Self {
        let file = paths.state.join("projects.toml");
        let list = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| toml::from_str::<File>(&t).ok())
            .map(|f| f.project)
            .unwrap_or_default();
        Self { file, list }
    }

    /// Pinned first, then the most recently opened.
    pub fn list(&self) -> Vec<Project> {
        let mut v = self.list.clone();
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

    /// Whether the folder `dir` is a project the user trusts (one not listed is not).
    pub fn trusted(&self, dir: &Path) -> bool {
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.list.iter().any(|p| p.path == dir && p.trusted)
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
        if let Some(p) = self.list.iter_mut().find(|p| p.id == id) {
            p.last_opened = now_secs();
            return Ok(p.clone());
        }
        let p = Project {
            id,
            name: display_name(&path),
            path,
            last_opened: now_secs(),
            pinned: false,
            trusted: false,
            trust_pending: false,
        };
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
    /// empty one goes back to the folder's name.
    pub fn update(&mut self, id: &ProjectId, flags: &ProjectFlags) -> Option<(Project, bool)> {
        let p = self.list.iter_mut().find(|p| &p.id == id)?;
        let before = p.clone();
        if let Some(pinned) = flags.pinned {
            p.pinned = pinned;
        }
        if let Some(trusted) = flags.trusted {
            p.trusted = trusted;
        }
        if let Some(name) = &flags.name {
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            p.name = if name.is_empty() {
                display_name(&p.path)
            } else {
                name
            };
        }
        Some((p.clone(), *p != before))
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
            self.list.push(Project {
                id: project_id(&path),
                name: display_name(&path),
                last_opened: sessions.first().map(|s| s.updated).unwrap_or(0),
                path,
                pinned: false,
                trusted: false,
                trust_pending: false,
            });
            added += 1;
        }
        added
    }

    pub fn save(&self) -> std::io::Result<()> {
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
            v: 1,
            id: low_types::SessionId("s1".into()),
            cwd: work.display().to_string(),
            created: "2026-11-27 10:00".into(),
            model: "mock/m".into(),
            low: "0.1.0".into(),
        });
        let mut index = SessionIndex::open(&paths);
        let mut p = Projects::load(&paths);
        assert_eq!(p.discover(&paths, &mut index), 1);
        assert_eq!(p.list()[0].path, work);
        assert_eq!(p.discover(&paths, &mut index), 0, "only once");
        let _ = std::fs::remove_dir_all(&home);
    }
}
