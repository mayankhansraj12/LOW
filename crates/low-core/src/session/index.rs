//! A cache of session summaries for the app's sidebar.
//!
//! [`super::list`] reads every log in full, which is fine for `low sessions` but too slow
//! for a list on screen. The index (`<state>/sessions/index.json`) keeps each log's summary
//! keyed by path, and re-reads a log only when its size or modification time changed.

use crate::config::Paths;
use low_types::{Origin, SessionId, SessionMeta};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    size: u64,
    mtime: i64,
    cwd: String,
    meta: SessionMeta,
    /// No conversation in it ([`super::LoadedSession::is_empty`]): not listed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    empty: bool,
}

/// The index's format: 2 since empty sessions are left out (every log is read again once).
const VERSION: u32 = 2;

#[derive(Debug, Default, Serialize, Deserialize)]
struct IndexFile {
    v: u32,
    entries: BTreeMap<PathBuf, Entry>,
}

pub struct SessionIndex {
    file: PathBuf,
    data: IndexFile,
    dirty: bool,
    /// Titles given by a rename that a log may not show yet (an open session's engine
    /// writes the record a moment later), by log. Dropped once the log has it.
    renamed: HashMap<PathBuf, String>,
}

fn stamp(path: &Path) -> Option<(u64, i64)> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    Some((md.len(), mtime))
}

/// A log's entry. A session opened and left before drafts existed (a header, nothing
/// said) is not listed, and its files go when nothing else is in it and no process has it
/// open: `None` then.
fn summarise(path: &Path, size: u64, mtime: i64) -> Option<Entry> {
    let s = super::load(path).ok()?;
    if s.is_empty() && !s.content && !super::lock::open_anywhere(path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(super::lock::lock_path(path));
        if let Some(dir) = path.file_stem().map(|stem| path.with_file_name(stem)) {
            let _ = std::fs::remove_dir_all(dir);
        }
        return None;
    }
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let id = s
        .info
        .as_ref()
        .map(|i| i.id.clone())
        .unwrap_or(SessionId(stem));
    Some(Entry {
        size,
        mtime,
        cwd: s.info.as_ref().map(|i| i.cwd.clone()).unwrap_or_default(),
        meta: SessionMeta {
            forked_from: s.forked_from.clone(),
            // An earlier version's built-in is the one built-in: no profile to show.
            profile: s
                .profile
                .clone()
                .filter(|p| crate::profiles::canonical(p) != crate::profiles::DEFAULT),
            title: s.title(),
            model: s.model.clone(),
            turns: s.items.iter().filter(|i| i.origin == Origin::User).count() as u32,
            updated: mtime,
            cost_usd: s.stats.cost_usd,
            id,
        },
        empty: s.is_empty(),
    })
}

impl SessionIndex {
    pub fn open(paths: &Paths) -> Self {
        let file = paths.sessions_dir().join("index.json");
        let data = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<IndexFile>(&t).ok())
            .filter(|d| d.v == VERSION)
            .unwrap_or(IndexFile {
                v: VERSION,
                ..Default::default()
            });
        Self {
            file,
            data,
            dirty: false,
            renamed: HashMap::new(),
        }
    }

    /// List the session saved at `log` under `title` from now on, even before its log
    /// says so.
    pub fn set_title(&mut self, log: &Path, title: &str) {
        self.renamed.insert(log.to_path_buf(), title.to_string());
    }

    /// The sessions saved for a project folder (`<state>/sessions/<key>/`), newest first,
    /// without those with no conversation in them. Only logs that changed since the last
    /// call are read.
    pub fn project(&mut self, project_dir: &Path) -> Vec<SessionMeta> {
        let mut seen = Vec::new();
        if let Ok(rd) = std::fs::read_dir(project_dir) {
            for e in rd.flatten() {
                let path = e.path();
                if path.extension().is_none_or(|x| x != "jsonl") {
                    continue;
                }
                let Some((size, mtime)) = stamp(&path) else {
                    continue;
                };
                let fresh = self
                    .data
                    .entries
                    .get(&path)
                    .is_some_and(|en| en.size == size && en.mtime == mtime);
                if !fresh {
                    match summarise(&path, size, mtime) {
                        Some(entry) => {
                            if self.renamed.get(&path) == Some(&entry.meta.title) {
                                self.renamed.remove(&path);
                            }
                            self.data.entries.insert(path.clone(), entry);
                            self.dirty = true;
                        }
                        // Pruned: an empty session's files are gone.
                        None if !path.exists() => continue,
                        None => {}
                    }
                }
                seen.push(path);
            }
        }
        let gone: Vec<PathBuf> = self
            .data
            .entries
            .keys()
            .filter(|p| p.parent() == Some(project_dir) && !seen.contains(p))
            .cloned()
            .collect();
        for p in gone {
            self.data.entries.remove(&p);
            self.renamed.remove(&p);
            self.dirty = true;
        }
        let mut out: Vec<SessionMeta> = self
            .data
            .entries
            .iter()
            .filter(|(p, e)| p.parent() == Some(project_dir) && !e.empty)
            .map(|(p, e)| {
                let mut meta = e.meta.clone();
                if let Some(title) = self.renamed.get(p) {
                    meta.title = title.clone();
                }
                meta
            })
            .collect();
        out.sort_by_key(|m| std::cmp::Reverse(m.updated));
        out
    }

    /// The folder a project's sessions were recorded in, from any indexed log there.
    pub fn cwd_of(&self, project_dir: &Path) -> Option<String> {
        self.data
            .entries
            .iter()
            .find(|(p, e)| p.parent() == Some(project_dir) && !e.cwd.is_empty())
            .map(|(_, e)| e.cwd.clone())
    }

    /// Write the index if anything changed.
    pub fn save(&mut self) -> std::io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.file.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec(&self.data).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, &self.file)?;
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Record, SessionLog};
    use low_types::{ContentBlock, ItemId, Message, Role, TranscriptItem};

    fn write_session(dir: &Path, id: &str, first_message: &str) -> PathBuf {
        let path = dir.join(format!("{id}.jsonl"));
        let mut log = SessionLog::open(&path).unwrap();
        log.write(&Record::Session {
            shell: None,
            forked_from: None,
            profile: None,
            v: 1,
            id: SessionId(id.into()),
            cwd: "/projects/demo".into(),
            created: "2026-11-27 10:00".into(),
            model: "mock/demo".into(),
            low: "0.1.0".into(),
        });
        log.write(&Record::Item {
            item: TranscriptItem {
                id: ItemId(1),
                origin: Origin::User,
                message: Message {
                    role: Role::User,
                    content: vec![ContentBlock::Text {
                        text: first_message.into(),
                    }],
                    control: None,
                },
                tokens: Default::default(),
                epoch: 0,
                turn: 1,
                shown: Default::default(),
            },
        });
        path
    }

    #[test]
    fn reads_new_and_changed_logs_only_and_drops_deleted_ones() {
        let home = std::env::temp_dir().join(format!("low-index-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let dir = paths.sessions_dir().join("-projects-demo");
        std::fs::create_dir_all(&dir).unwrap();
        let a = write_session(&dir, "a", "fix the parser");
        write_session(&dir, "b", "add a test");

        let mut idx = SessionIndex::open(&paths);
        let list = idx.project(&dir);
        assert_eq!(list.len(), 2);
        assert!(
            list.iter()
                .any(|m| m.title == "fix the parser" && m.turns == 1)
        );
        assert_eq!(idx.cwd_of(&dir).as_deref(), Some("/projects/demo"));
        idx.save().unwrap();

        // A fresh index reads from the cache file.
        let mut again = SessionIndex::open(&paths);
        assert_eq!(again.project(&dir).len(), 2);
        assert!(!again.dirty, "nothing re-read");

        std::fs::remove_file(&a).unwrap();
        let list = again.project(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "add a test");
        let _ = std::fs::remove_dir_all(&home);
    }

    fn header(dir: &Path, id: &str) -> (PathBuf, SessionLog) {
        let path = dir.join(format!("{id}.jsonl"));
        let mut log = SessionLog::open(&path).unwrap();
        log.write(&Record::Session {
            shell: None,
            forked_from: None,
            profile: None,
            v: 1,
            id: SessionId(id.into()),
            cwd: "/projects/demo".into(),
            created: "2026-11-27 10:00".into(),
            model: "mock/demo".into(),
            low: "0.1.0".into(),
        });
        (path, log)
    }

    #[test]
    fn sessions_with_nothing_said_are_not_listed_and_bare_ones_are_pruned() {
        let home = std::env::temp_dir().join(format!("low-index-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let dir = paths.sessions_dir().join("-projects-demo");
        std::fs::create_dir_all(&dir).unwrap();
        write_session(&dir, "talked", "fix the parser");
        // Opened and left by an earlier version: a header and a model switch.
        let (bare, mut log) = header(&dir, "bare");
        log.write(&Record::Resume {
            shell: None,
            at: "2026-11-27 10:01".into(),
            model: "mock/other".into(),
        });
        std::fs::create_dir_all(dir.join("bare/spill")).unwrap();
        // Nothing said, but a pin: hidden, and kept.
        let (pinned, mut log) = header(&dir, "pinned");
        log.write(&Record::Pins {
            pins: vec!["note".into()],
        });
        // A command the user ran: a conversation.
        let (_, mut log) = header(&dir, "shell");
        log.write(&Record::Shell {
            command: "ls".into(),
        });
        // Bare, but open in a live process: kept.
        let (held, _) = header(&dir, "held");
        std::fs::write(
            crate::session::lock::lock_path(&held),
            format!(r#"{{"pid":{},"owner":"app"}}"#, std::process::id()),
        )
        .unwrap();

        let mut idx = SessionIndex::open(&paths);
        let mut ids: Vec<String> = idx.project(&dir).into_iter().map(|m| m.id.0).collect();
        ids.sort();
        assert_eq!(ids, ["shell", "talked"]);
        assert!(!bare.exists() && !dir.join("bare").exists(), "pruned");
        assert!(pinned.exists() && held.exists(), "kept");
        assert_eq!(crate::session::list(&dir).len(), 2, "`low sessions` agrees");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_rename_is_listed_before_its_log_has_it() {
        let home = std::env::temp_dir().join(format!("low-index-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let dir = paths.sessions_dir().join("-projects-demo");
        std::fs::create_dir_all(&dir).unwrap();
        let a = write_session(&dir, "a", "fix the parser");
        let mut idx = SessionIndex::open(&paths);
        assert_eq!(idx.project(&dir)[0].title, "fix the parser");

        idx.set_title(&a, "Parser fixes");
        assert_eq!(idx.project(&dir)[0].title, "Parser fixes");
        // The log grows before the title record lands: the new title still shows.
        let mut log = SessionLog::open(&a).unwrap();
        log.write(&Record::Pins { pins: Vec::new() });
        assert_eq!(idx.project(&dir)[0].title, "Parser fixes");
        log.write(&Record::Title {
            title: "Parser fixes".into(),
        });
        assert_eq!(idx.project(&dir)[0].title, "Parser fixes");
        assert!(idx.renamed.is_empty(), "the log has it now");
        let _ = std::fs::remove_dir_all(&home);
    }
}
