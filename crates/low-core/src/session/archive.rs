//! Archived sessions: left out of the app's list, kept on disk.
//!
//! `<state>/sessions/archived.json` names them as `<project-key>/<id>`. Archiving never
//! touches a session's log, so `low --resume` and `low sessions` still find it.

use crate::config::Paths;
use low_types::SessionId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    v: u32,
    #[serde(default)]
    sessions: BTreeSet<String>,
}

pub struct Archive {
    file: PathBuf,
    sessions: BTreeSet<String>,
}

fn key(project_key: &str, id: &SessionId) -> String {
    format!("{project_key}/{}", id.0)
}

impl Archive {
    pub fn load(paths: &Paths) -> Self {
        let file = paths.sessions_dir().join("archived.json");
        let sessions = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<File>(&t).ok())
            .map(|f| f.sessions)
            .unwrap_or_default();
        Self { file, sessions }
    }

    /// `project_key` is the folder the project's sessions are saved in
    /// ([`crate::engine::project_key`]).
    pub fn contains(&self, project_key: &str, id: &SessionId) -> bool {
        self.sessions.contains(&key(project_key, id))
    }

    /// Archive a session or bring it back; `true` when that changed anything.
    pub fn set(&mut self, project_key: &str, id: &SessionId, archived: bool) -> bool {
        let k = key(project_key, id);
        if archived {
            self.sessions.insert(k)
        } else {
            self.sessions.remove(&k)
        }
    }

    /// The sessions of a project whose folder moved are saved under its new key now:
    /// archived ones stay archived. `true` when that changed anything.
    pub fn rekey(&mut self, old_key: &str, new_key: &str) -> bool {
        let prefix = format!("{old_key}/");
        let moved: Vec<String> = self
            .sessions
            .iter()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        for k in &moved {
            self.sessions.remove(k);
            self.sessions
                .insert(format!("{new_key}/{}", &k[prefix.len()..]));
        }
        !moved.is_empty()
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let body = serde_json::to_vec(&File {
            v: 1,
            sessions: self.sessions.clone(),
        })
        .map_err(std::io::Error::other)?;
        let tmp = self.file.with_extension("json.tmp");
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_restores_and_reloads() {
        let home = std::env::temp_dir().join(format!("low-archive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let a = SessionId("20261127-0915-k3f9aq".into());
        let b = SessionId("20261127-0931-r7c2xd".into());

        let mut arc = Archive::load(&paths);
        assert!(!arc.contains("-p", &a));
        assert!(arc.set("-p", &a, true));
        assert!(!arc.set("-p", &a, true), "already archived");
        assert!(arc.set("-p", &b, true));
        assert!(!arc.contains("-other", &a), "per project");
        arc.save().unwrap();

        let mut again = Archive::load(&paths);
        assert!(again.contains("-p", &a) && again.contains("-p", &b));
        assert!(again.set("-p", &a, false));
        assert!(!again.set("-p", &a, false));
        again.save().unwrap();
        let last = Archive::load(&paths);
        assert!(!last.contains("-p", &a) && last.contains("-p", &b));
        let _ = std::fs::remove_dir_all(&home);
    }
}
