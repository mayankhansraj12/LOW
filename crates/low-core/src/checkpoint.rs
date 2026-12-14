//! Command checkpoints (plan-windows-shell 2.4): LOW's own scan of the project before and
//! after each foreground `bash` command that may write, so a rewind and Review cover what
//! commands change, not only edits. The changes feed the session's list of
//! [`FileChange`]s like an edit's, so `changes.rs` derives Review, revert and rewind from
//! them with no other path.
//!
//! - **Before** a command, the project is walked ([`scan`]); a file whose stat does not
//!   match the [`manifest`] has its content kept in the [`pool`] and the manifest updated.
//!   That covers what the user or an `edit` changed since the last scan, so none of it is
//!   blamed on the command. The first scan of a session keeps every file once.
//! - **After** it, the walk again: a new path, a missing one, and a changed content, link
//!   target or mode are the command's [`FileChange`]s, with its call id. The new content is
//!   kept, so it is the "before" of the next command.
//! - **Bounds** (`[rewind]`): more files than `max_files`, or a walk longer than
//!   `max_scan_ms`, turns tracking off for the session with one notice; a file larger than
//!   `max_file_mb` is noted as changed but not kept (`unkept`), and cannot be put back.
//! - git's HEAD is read before and after: a command that moved it is noted, so a rewind's
//!   preview can say it does not change history.
//!
//! A sub-agent's commands are scanned by its parent's [`Checkpoints`], and their changes go
//! to the list it was [attached](Checkpoints::attach) to: the parent's.

mod manifest;
mod pool;
mod scan;

use crate::config::RewindConfig;
use crate::tools::{FileChange, ToolState};
use manifest::{Entry, Meta};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// The session's scanner of its project, shared by its sub-agents.
pub struct Checkpoints {
    inner: Arc<Inner>,
}

struct Inner {
    project: PathBuf,
    cfg: RewindConfig,
    manifest_path: PathBuf,
    pool: pool::Pool,
    /// LOW's own folders, never walked when they are inside the project.
    skip: Vec<PathBuf>,
    /// Held through a scan: one at a time.
    scan: Mutex<Scan>,
    /// Asked by the rewind and Review while a scan may be running.
    meta: Mutex<Meta>,
    notices: Mutex<Vec<String>>,
    /// The change list a command's changes go to (the session's, for its sub-agents too).
    list: OnceLock<Arc<Mutex<ToolState>>>,
}

#[derive(Default)]
struct Scan {
    files: BTreeMap<String, Entry>,
    dirs: BTreeMap<String, Option<String>>,
    loaded: bool,
    /// Changed since the manifest was last written.
    dirty: bool,
    /// A bound stopped tracking for this session.
    off: bool,
    swept: bool,
}

impl std::fmt::Debug for Checkpoints {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Checkpoints")
            .field("project", &self.inner.project)
            .field("cfg", &self.inner.cfg)
            .finish_non_exhaustive()
    }
}

impl Default for Checkpoints {
    /// Tracks nothing: there is no project.
    fn default() -> Self {
        Checkpoints::new(Path::new(""), Path::new(""), &RewindConfig::default())
    }
}

impl Checkpoints {
    /// The scanner of `project` for a session whose folder is `session_dir`
    /// (`<state>/sessions/<project>/<id>`): its manifest is `<session_dir>/manifest.json`,
    /// its pool `<state>/sessions/<project>/pool`.
    pub fn new(project: &Path, session_dir: &Path, cfg: &RewindConfig) -> Checkpoints {
        let (pool_dir, skip) = layout(session_dir);
        Checkpoints {
            inner: Arc::new(Inner {
                project: project.to_path_buf(),
                cfg: cfg.clone(),
                manifest_path: session_dir.join("manifest.json"),
                pool: pool::Pool::new(pool_dir, session_dir.join("snapshots")),
                skip,
                scan: Mutex::new(Scan::default()),
                meta: Mutex::new(Meta::default()),
                notices: Mutex::new(Vec::new()),
                list: OnceLock::new(),
            }),
        }
    }

    /// The project it scans.
    pub fn project(&self) -> &Path {
        &self.inner.project
    }

    /// `[rewind]` as it applies.
    pub fn config(&self) -> &RewindConfig {
        &self.inner.cfg
    }

    /// The change list commands' changes go to: the session's. The first one attached
    /// stays, so a sub-agent given its parent's scanner adds to its parent's list.
    pub fn attach(&self, list: Arc<Mutex<ToolState>>) {
        let _ = self.inner.list.set(list);
    }

    /// Before the command of `call_id`: what changed since the last scan is stored, so
    /// none of it is blamed on the command. `None` when commands are not tracked here
    /// (`[rewind] commands = false`, or past a bound).
    pub async fn before(&self, call_id: &str) -> Option<Guard> {
        if !self.inner.cfg.commands || self.inner.project.as_os_str().is_empty() {
            return None;
        }
        let inner = self.inner.clone();
        let head = tokio::task::spawn_blocking(move || inner.before())
            .await
            .ok()
            .flatten()?;
        Some(Guard {
            inner: self.inner.clone(),
            call_id: call_id.to_string(),
            head,
        })
    }

    /// The notices to show, each once a session (a bound turned tracking off).
    pub fn take_notices(&self) -> Vec<String> {
        std::mem::take(&mut *self.inner.notices.lock().unwrap())
    }

    /// The call ids of the commands that changed files in this session.
    pub fn commands(&self) -> BTreeSet<String> {
        self.inner.meta.lock().unwrap().commands.clone()
    }

    /// `dir` was made by a command: a rewind that empties it removes it.
    pub fn made_dir(&self, dir: &Path) -> bool {
        let Ok(rel) = dir.strip_prefix(&self.inner.project) else {
            return false;
        };
        // By components: `a/b` and `a\b` are one folder on Windows.
        let meta = self.inner.meta.lock().unwrap();
        meta.made.iter().any(|m| Path::new(m) == rel)
    }

    /// A user message (a checkpoint) starts now: [`Checkpoints::moved_since`] counts from
    /// here.
    pub fn mark(&self, item: low_types::ItemId) {
        let mut meta = self.inner.meta.lock().unwrap();
        let n = meta.moved.len();
        meta.marks.insert(item.0, n);
    }

    /// A command after the user message `item` made a commit or changed the branch.
    pub fn moved_since(&self, item: low_types::ItemId) -> bool {
        let meta = self.inner.meta.lock().unwrap();
        meta.marks
            .get(&item.0)
            .is_some_and(|&n| meta.moved.len() > n)
    }
}

/// Held around one command: [`Guard::after`] when it ended gives what it changed.
#[derive(Debug)]
pub struct Guard {
    inner: Arc<Inner>,
    call_id: String,
    /// git's HEAD and its commit before the command.
    head: Option<String>,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

impl Guard {
    /// The changes the command made, each with its call id. When the scanner is attached
    /// to a change list, they are added to it here and nothing is returned.
    pub async fn after(self) -> Vec<FileChange> {
        let Guard {
            inner,
            call_id,
            head,
        } = self;
        let scanner = inner.clone();
        let changes = tokio::task::spawn_blocking(move || scanner.after(&call_id, head))
            .await
            .unwrap_or_default();
        match inner.list.get() {
            Some(list) if !changes.is_empty() => {
                list.lock().unwrap().changes.extend(changes);
                Vec::new()
            }
            _ => changes,
        }
    }
}

impl Inner {
    /// The scan before a command: `Some(git's HEAD)` when it is tracked.
    fn before(&self) -> Option<Option<String>> {
        let mut st = self.scan.lock().unwrap();
        if st.off {
            return None;
        }
        if !st.loaded {
            let m = manifest::load(&self.manifest_path);
            st.files = m.files;
            st.dirs = m.dirs;
            // Marks made before the first scan (this session's first message) stay.
            let mut meta = self.meta.lock().unwrap();
            let marks = std::mem::take(&mut meta.marks);
            *meta = m.meta;
            meta.marks.extend(marks);
            drop(meta);
            st.loaded = true;
        }
        let walk = match self.walk() {
            Ok(w) => w,
            Err(stop) => {
                self.turn_off(&mut st, stop);
                return None;
            }
        };
        self.sync(&mut st, walk, None);
        if !st.swept {
            st.swept = true;
            self.pool.sweep();
        }
        if std::mem::take(&mut st.dirty) {
            self.save(&st);
        }
        Some(git_head(&self.project))
    }

    /// The scan after the command of `call`: what it changed.
    fn after(&self, call: &str, head: Option<String>) -> Vec<FileChange> {
        let mut st = self.scan.lock().unwrap();
        if st.off {
            return Vec::new();
        }
        let walk = match self.walk() {
            Ok(w) => w,
            Err(stop) => {
                self.turn_off(&mut st, stop);
                return Vec::new();
            }
        };
        let changes = self.sync(&mut st, walk, Some(call));
        let now = git_head(&self.project);
        {
            let mut meta = self.meta.lock().unwrap();
            if !changes.is_empty() {
                meta.commands.insert(call.to_string());
            }
            if now.is_some() && now != head {
                meta.moved.push(call.to_string());
                st.dirty = true;
            }
        }
        if std::mem::take(&mut st.dirty) {
            self.save(&st);
        }
        changes
    }

    fn walk(&self) -> Result<scan::Walk, scan::Stop> {
        scan::walk(
            &self.project,
            &self.skip,
            self.cfg.max_files,
            self.cfg.max_scan_ms,
        )
    }

    /// A bound was passed: no more tracking this session, said once.
    fn turn_off(&self, st: &mut Scan, stop: scan::Stop) {
        st.off = true;
        let text = match stop {
            scan::Stop::TooMany => low_view::words::fill(
                low_view::words::COMMANDS_NOT_TRACKED,
                &[("n", &thousands(self.cfg.max_files))],
            ),
            scan::Stop::TooSlow => format!(
                "Changes made by commands are not tracked in this project: looking through its files takes longer than {}. Rewind and Review cover edits only.",
                seconds(self.cfg.max_scan_ms)
            ),
        };
        tracing::info!("{text}");
        self.notices.lock().unwrap().push(text);
    }

    /// Bring the manifest to what `walk` found, keeping each changed content. With `call`,
    /// the differences are that command's changes.
    fn sync(&self, st: &mut Scan, walk: scan::Walk, call: Option<&str>) -> Vec<FileChange> {
        let started = scan::nanos(walk.started);
        let mut changes = Vec::new();
        let mut files = BTreeMap::new();
        for (rel, stat) in walk.files {
            let old = st.files.remove(&rel);
            let entry = match old {
                Some(ref o) if !o.racy && o.same_stat(&stat) => o.clone(),
                _ => {
                    st.dirty = true;
                    self.record(&rel, &stat, started)
                }
            };
            if let Some(call) = call {
                match &old {
                    None => changes.push(FileChange {
                        path: self.project.join(&rel),
                        pre: None,
                        call_id: call.to_string(),
                        revert: false,
                        mode: None,
                        link: None,
                        unkept: None,
                    }),
                    Some(o) if o.changed_to(&entry) => changes.push(self.change(&rel, o, call)),
                    Some(_) => {}
                }
            }
            files.insert(rel, entry);
        }
        // What is left was not found: deleted.
        for (rel, o) in std::mem::take(&mut st.files) {
            st.dirty = true;
            if let Some(call) = call {
                changes.push(self.change(&rel, &o, call));
            }
        }
        st.files = files;
        let mut dirs = BTreeMap::new();
        for d in walk.dirs {
            let made = match st.dirs.remove(&d) {
                Some(made) => made,
                None => {
                    st.dirty = true;
                    call.map(str::to_string)
                }
            };
            dirs.insert(d, made);
        }
        st.dirty |= !st.dirs.is_empty();
        st.dirs = dirs;
        self.meta.lock().unwrap().made = st
            .dirs
            .iter()
            .filter(|(_, m)| m.is_some())
            .map(|(d, _)| d.clone())
            .collect();
        changes
    }

    /// The manifest's entry for a file whose stat changed, its content kept when it can be.
    fn record(&self, rel: &str, stat: &scan::Stat, started: i64) -> Entry {
        let max = self.cfg.max_file_mb.saturating_mul(1024 * 1024);
        let sha = match &stat.link {
            Some(target) => self.pool.keep_bytes(&link_bytes(target)).ok(),
            None if stat.size > max => None,
            None => match self.pool.keep(&self.project.join(rel), stat.size, max) {
                Ok(pool::Kept::Hash(h)) => Some(h),
                Ok(pool::Kept::TooLarge(_)) => None,
                Err(e) => {
                    // Locked or gone meanwhile: noted as changed, not kept.
                    tracing::debug!("checkpoint: cannot keep {rel}: {e}");
                    None
                }
            },
        };
        Entry {
            size: stat.size,
            mtime: stat.mtime,
            ctime: stat.ctime,
            ino: stat.ino,
            mode: stat.mode,
            link: stat
                .link
                .as_deref()
                .and_then(Path::to_str)
                .map(str::to_string),
            sha,
            racy: stat.mtime >= started.saturating_sub(2_000_000_000),
        }
    }

    /// The change a command made to a file that was `old`.
    fn change(&self, rel: &str, old: &Entry, call: &str) -> FileChange {
        FileChange {
            path: self.project.join(rel),
            // Never `None` for a file that existed (a rewind would delete it): a file not
            // kept has an empty hash, which no saved copy has.
            pre: Some(old.sha.clone().unwrap_or_default()),
            call_id: call.to_string(),
            revert: false,
            mode: old.mode,
            link: old.link.as_ref().map(PathBuf::from),
            unkept: old.unkept().then_some(old.size),
        }
    }

    fn save(&self, st: &Scan) {
        let meta = self.meta.lock().unwrap().clone();
        if let Err(e) = manifest::save(&self.manifest_path, &st.files, &st.dirs, &meta) {
            tracing::warn!(
                "checkpoint: cannot write {}: {e}",
                self.manifest_path.display()
            );
        }
    }
}

/// The pool's folder and the folders never walked, from a session's folder.
fn layout(session_dir: &Path) -> (PathBuf, Vec<PathBuf>) {
    let sessions = session_dir
        .ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == "sessions"));
    let project_dir =
        sessions.and_then(|s| session_dir.ancestors().find(|a| a.parent() == Some(s)));
    match (sessions, project_dir) {
        (Some(sessions), Some(project_dir)) => {
            let pool = project_dir.join("pool");
            let mut skip = vec![session_dir.to_path_buf(), pool.clone()];
            if let Some(state) = sessions.parent() {
                skip.push(state.to_path_buf());
                // `LOW_HOME`'s layout: its config, data and cache beside the state.
                if state.file_name().is_some_and(|n| n == "state")
                    && let Some(home) = state.parent()
                {
                    skip.push(home.to_path_buf());
                }
            }
            (pool, skip)
        }
        _ => {
            let pool = session_dir.parent().unwrap_or(session_dir).join("pool");
            (pool.clone(), vec![session_dir.to_path_buf(), pool])
        }
    }
}

/// A link's target as the bytes kept for it: what Review shows as its content, like git.
fn link_bytes(target: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        target.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        target.to_string_lossy().into_owned().into_bytes()
    }
}

/// git's HEAD for `project` (in it or a folder above it), with the commit its branch is at:
/// `None` outside a repository.
fn git_head(project: &Path) -> Option<String> {
    let dotgit = project
        .ancestors()
        .map(|a| a.join(".git"))
        .find(|p| p.exists())?;
    let gitdir = if dotgit.is_file() {
        // A worktree or a submodule: `gitdir: <path>`.
        let text = std::fs::read_to_string(&dotgit).ok()?;
        let to = text.trim().strip_prefix("gitdir:")?.trim();
        dotgit.parent()?.join(to)
    } else {
        dotgit
    };
    let head = std::fs::read_to_string(gitdir.join("HEAD"))
        .ok()?
        .trim()
        .to_string();
    let Some(name) = head.strip_prefix("ref:").map(str::trim) else {
        return Some(head);
    };
    let common = std::fs::read_to_string(gitdir.join("commondir"))
        .ok()
        .map(|c| gitdir.join(c.trim()))
        .unwrap_or_else(|| gitdir.clone());
    let at = [&gitdir, &common]
        .iter()
        .find_map(|d| std::fs::read_to_string(d.join(name)).ok())
        .map(|s| s.trim().to_string())
        .or_else(|| {
            let packed = std::fs::read_to_string(common.join("packed-refs")).ok()?;
            packed.lines().find_map(|l| {
                let (sha, r) = l.split_once(' ')?;
                (r == name).then(|| sha.to_string())
            })
        })
        .unwrap_or_default();
    Some(format!("{head} {at}"))
}

/// `20,000`.
fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1.5 s`, `2 s`.
fn seconds(ms: u64) -> String {
    if ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        let tenths = ms.div_ceil(100);
        format!("{}.{} s", tenths / 10, tenths % 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_words() {
        assert_eq!(thousands(20_000), "20,000");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(seconds(1500), "1.5 s");
        assert_eq!(seconds(2000), "2 s");
        assert_eq!(seconds(0), "0 s");
    }

    #[test]
    fn the_pool_is_beside_the_sessions_and_low_home_is_skipped() {
        let s = Path::new("/h/state/sessions/proj/abc");
        let (pool, skip) = layout(s);
        assert_eq!(pool, Path::new("/h/state/sessions/proj/pool"));
        assert!(skip.contains(&PathBuf::from("/h/state")));
        assert!(skip.contains(&PathBuf::from("/h")));
        // A sub-agent's folder is in its parent's.
        let (pool, _) = layout(Path::new("/h/state/sessions/proj/abc/agents/def"));
        assert_eq!(pool, Path::new("/h/state/sessions/proj/pool"));
        let (pool, _) = layout(Path::new("/x/s1"));
        assert_eq!(pool, Path::new("/x/pool"));
    }

    #[test]
    fn git_head_follows_its_branch() {
        let d = crate::tools::testutil::tempdir("githead");
        assert_eq!(
            git_head(&d.join("none-here-either")).is_some(),
            git_head(&d).is_some()
        );
        std::fs::create_dir_all(d.join(".git/refs/heads")).unwrap();
        std::fs::write(d.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let empty = git_head(&d).unwrap();
        std::fs::write(d.join(".git/refs/heads/main"), "aaa\n").unwrap();
        let one = git_head(&d).unwrap();
        assert_ne!(empty, one);
        std::fs::remove_file(d.join(".git/refs/heads/main")).unwrap();
        std::fs::write(d.join(".git/packed-refs"), "# pack\nbbb refs/heads/main\n").unwrap();
        assert_eq!(git_head(&d).unwrap(), "ref: refs/heads/main bbb");
        let _ = std::fs::remove_dir_all(&d);
    }
}
