//! Projects: the folders the user works in, listed in `<state>/projects.toml`.
//!
//! Folders used from the terminal before the app existed are found from their saved
//! sessions ([`Projects::discover`]), so they appear in the app's sidebar too.
//!
//! Whether a project is trusted comes from `trust.toml` ([`crate::trust`]), not from this
//! file: `Project::trusted` and `Project::trust_pending` are filled in from it.
//!
//! A very broad folder ([`broad`]: the home folder, `/`, the top-level Desktop, ...) is
//! never worked in without asking: `Project::broad` says so until the user chooses "Work
//! here", which `acks.toml` keeps ([`crate::acks`]).

use crate::acks::Acks;
use crate::config::Paths;
use crate::session::index::SessionIndex;
use crate::trust::{self, Trust};
pub use low_types::Broad;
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

// ---------------------------------------------------------------------------------------
// Very broad folders
// ---------------------------------------------------------------------------------------

/// The names of the home folder's own folders that are as broad as the home folder.
const BROAD_IN_HOME: [&str; 3] = ["Desktop", "Documents", "Downloads"];
/// The names of the folders right under a root that hold every user's home folder.
const BROAD_UNDER_ROOT: [&str; 3] = ["Users", "home", "root"];

/// What kind of very broad folder `path` is, if it is one: the one rule for a folder LOW
/// does not work in without asking (docs/trust.md). Judged against the real home folder;
/// [`broad_in`] takes another.
pub fn broad(path: &Path) -> Option<Broad> {
    broad_in(path, std::env::home_dir().as_deref())
}

/// Whether `path` is a very broad folder ([`broad`]).
pub fn is_broad(path: &Path) -> bool {
    broad(path).is_some()
}

/// [`broad`] with the home folder given (`None`: no home folder is known):
///
/// - the home folder itself is [`Broad::Home`];
/// - `/` (or a drive's root, `C:\`), the folders that hold the home folders (`/Users`,
///   `/home`, `/root`, `C:\Users`), and the home folder's own `Desktop`, `Documents` and
///   `Downloads` are [`Broad::Wide`].
///
/// Folders inside them are not: `~/code/api` and `~/Documents/thesis` are projects. Paths
/// are compared by their real path when they exist, and without regard to case on macOS
/// and Windows.
pub fn broad_in(path: &Path, home: Option<&Path>) -> Option<Broad> {
    // As written and as the real path: `/home` is a link on macOS, `~` may be one too.
    let forms = |p: &Path| {
        let written: PathBuf = p.components().collect();
        let real = real(p);
        if real == written {
            vec![written]
        } else {
            vec![written, real]
        }
    };
    let paths = forms(path);
    if let Some(home) = home {
        let homes = forms(home);
        let any = |f: &dyn Fn(&Path) -> PathBuf| {
            paths.iter().any(|p| homes.iter().any(|h| same(p, &f(h))))
        };
        if any(&|h| h.to_path_buf()) {
            return Some(Broad::Home);
        }
        if BROAD_IN_HOME.iter().any(|name| any(&|h| h.join(name))) {
            return Some(Broad::Wide);
        }
    }
    let wide = |p: &PathBuf| {
        let Some(parent) = p.parent() else {
            return true;
        };
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
        parent.parent().is_none()
            && name.is_some_and(|n| BROAD_UNDER_ROOT.iter().any(|b| same_name(b, &n)))
    };
    paths.iter().any(wide).then_some(Broad::Wide)
}

/// Whether the terminal asks before working in `path`: the kind of very broad folder it
/// is ([`broad_in`], against `home`), unless the user chose "Work here" in it.
pub fn broad_unanswered(paths: &Paths, path: &Path, home: Option<&Path>) -> Option<Broad> {
    broad_in(path, home).filter(|_| !Acks::load(paths).works_here(path))
}

/// `path`'s real path when it exists (no `\\?\` prefix on Windows), without `.` and
/// trailing separators.
fn real(path: &Path) -> PathBuf {
    let p = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let p = match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) => PathBuf::from(rest),
        None => p,
    };
    p.components().collect()
}

/// Whether file systems here usually ignore case (macOS, Windows).
const FOLD_CASE: bool = cfg!(any(target_os = "macos", windows));

fn same_name(a: &str, b: &str) -> bool {
    if FOLD_CASE {
        a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

fn same(a: &Path, b: &Path) -> bool {
    same_name(&a.to_string_lossy(), &b.to_string_lossy())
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
    broad: BroadFacts,
    paths: Paths,
    /// `trust.toml` as it was when read: its modification time and size.
    trust_version: Option<(std::time::SystemTime, u64)>,
}

/// What `Project::broad` is judged by: the home folder, and the "Work here" answers.
struct BroadFacts {
    home: Option<PathBuf>,
    acks: Acks,
}

impl BroadFacts {
    fn of(&self, path: &Path) -> Option<Broad> {
        broad_in(path, self.home.as_deref()).filter(|_| !self.acks.works_here(path))
    }
}

/// `p.trusted` and `p.trust_pending` as `trust.toml` and the folder say, `p.missing` as
/// the disk does, and `p.broad` as the folder and `acks.toml` do.
fn with_trust(trust: &Trust, broad: &BroadFacts, p: &mut Project) {
    p.trusted = trust.decision(&p.path) == Some(true);
    p.trust_pending = trust::is_pending(trust, &p.path);
    p.missing = !p.path.is_dir();
    p.broad = if p.scratch { None } else { broad.of(&p.path) };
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
        let broad = BroadFacts {
            home: std::env::home_dir(),
            acks: Acks::load(paths),
        };
        for p in &mut list {
            with_trust(&trust, &broad, p);
        }
        Self {
            file,
            list,
            trust,
            broad,
            paths: paths.clone(),
            trust_version,
        }
    }

    /// Judge very broad folders against `home` rather than the real home folder (tests,
    /// and a host told its home: `HostConfig::home`).
    pub fn set_home(&mut self, home: Option<PathBuf>) {
        self.broad.home = home;
        for p in &mut self.list {
            with_trust(&self.trust, &self.broad, p);
        }
    }

    /// The kind of very broad folder `path` is, unless the user chose "Work here" in it.
    pub fn broad(&self, path: &Path) -> Option<Broad> {
        self.broad.of(path)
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
        // A terminal `low` may have been told "Work here" meanwhile.
        self.broad.acks = Acks::load(&self.paths);
        for p in &mut self.list {
            with_trust(&self.trust, &self.broad, p);
        }
    }

    /// Pinned first, then the most recently opened. Whether a folder waits for trust is
    /// looked at again, since its settings or commands may have appeared since.
    pub fn list(&self) -> Vec<Project> {
        let mut v = self.list.clone();
        for p in &mut v {
            with_trust(&self.trust, &self.broad, p);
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
            with_trust(&self.trust, &self.broad, p);
            return Ok(p.clone());
        }
        let mut p = Project {
            scratch: false,
            broad: None,
            id,
            name: display_name(&path),
            path,
            last_opened: now_secs(),
            pinned: false,
            trusted: false,
            trust_pending: false,
            missing: false,
        };
        with_trust(&self.trust, &self.broad, &mut p);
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
        with_trust(&self.trust, &self.broad, p);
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
            with_trust(&self.trust, &self.broad, p);
        }
        // Kept only for a folder that is broad; another has nothing to remember.
        if flags.work_here == Some(true) && self.broad.of(&p.path).is_some() {
            // Written at once: `acks.toml` keeps it, not `projects.toml`.
            if let Err(e) = self.broad.acks.work_here(&p.path) {
                tracing::warn!("cannot write {}: {e}", self.broad.acks.file().display());
            }
            with_trust(&self.trust, &self.broad, p);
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
        with_trust(&self.trust, &self.broad, p);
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
        let scratch_root = crate::scratch::root(paths);
        let scratch_root = std::fs::canonicalize(&scratch_root).unwrap_or(scratch_root);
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
                // A scratch folder a terminal `low` made ("Use a scratch folder").
                scratch: path.starts_with(&scratch_root),
                broad: None,
                id: project_id(&path),
                name: display_name(&path),
                last_opened: sessions.first().map(|s| s.updated).unwrap_or(0),
                path,
                pinned: false,
                trusted: false,
                trust_pending: false,
                missing: false,
            };
            with_trust(&self.trust, &self.broad, &mut p);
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
    fn very_broad_folders_are_the_home_folder_its_top_folders_and_roots() {
        let (root, _) = home("broad");
        let me = root.join("me");
        for d in [
            "Desktop",
            "Documents",
            "Downloads",
            "code/api",
            "Documents/thesis",
        ] {
            std::fs::create_dir_all(me.join(d)).unwrap();
        }
        let home = Some(me.as_path());
        assert_eq!(broad_in(&me, home), Some(Broad::Home));
        assert_eq!(broad_in(&me.join("."), home), Some(Broad::Home));
        assert_eq!(broad_in(&me.join("code/.."), home), Some(Broad::Home));
        for d in ["Desktop", "Documents", "Downloads"] {
            assert_eq!(broad_in(&me.join(d), home), Some(Broad::Wide), "{d}");
        }
        for d in ["code", "code/api", "Documents/thesis"] {
            assert_eq!(broad_in(&me.join(d), home), None, "{d}");
        }
        // A home folder's top folders, but not the user's home: a project like any other.
        assert_eq!(broad_in(&me.join("Desktop"), None), None);
        assert_eq!(broad_in(&root, home), None);
        // The roots, and the folders that hold everyone's home folder, whoever asks.
        for d in ["/", "/Users", "/home", "/root", "/Users/", "/home/."] {
            assert_eq!(broad_in(Path::new(d), home), Some(Broad::Wide), "{d}");
            assert_eq!(broad_in(Path::new(d), None), Some(Broad::Wide), "{d}");
        }
        for d in [
            "/Users/someone/code",
            "/home/someone/src",
            "/opt",
            "/usr/local",
        ] {
            assert_eq!(broad_in(Path::new(d), home), None, "{d}");
        }
        if FOLD_CASE {
            assert_eq!(broad_in(Path::new("/users"), None), Some(Broad::Wide));
            let upper = PathBuf::from(me.to_string_lossy().to_uppercase());
            assert_eq!(broad_in(&upper, home), Some(Broad::Home));
        }
        if cfg!(windows) {
            for d in [r"C:\", r"D:\", r"C:\Users", r"c:\users\"] {
                assert_eq!(broad_in(Path::new(d), None), Some(Broad::Wide), "{d}");
            }
            assert_eq!(broad_in(Path::new(r"C:\Users\me\code"), None), None);
        }
        // The real home folder is broad, as `is_broad` judges it.
        if let Some(h) = std::env::home_dir() {
            assert!(is_broad(&h));
        }
        assert!(is_broad(Path::new("/")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_broad_project_says_so_until_the_user_chooses_work_here() {
        let (root, paths) = home("work-here");
        let me = root.join("me");
        let api = me.join("code/api");
        std::fs::create_dir_all(&api).unwrap();
        let mut p = Projects::load(&paths);
        p.set_home(Some(me.clone()));
        let home_project = p.add(&me).unwrap();
        let api_project = p.add(&api).unwrap();
        assert_eq!(home_project.broad, Some(Broad::Home));
        assert_eq!(api_project.broad, None);
        assert_eq!(broad_unanswered(&paths, &me, Some(&me)), Some(Broad::Home));
        p.save().unwrap();
        // Listed as broad after a reload too; projects.toml is not what decides it.
        let mut again = Projects::load(&paths);
        again.set_home(Some(me.clone()));
        assert_eq!(
            again.get(&home_project.id).unwrap().broad,
            Some(Broad::Home)
        );

        let work_here = ProjectFlags {
            work_here: Some(true),
            ..Default::default()
        };
        let (now, changed) = again.update(&home_project.id, &work_here).unwrap();
        assert!(changed && now.broad.is_none());
        assert!(
            !again.update(&home_project.id, &work_here).unwrap().1,
            "once"
        );
        // Remembered in acks.toml, for the terminal and every app.
        assert!(Acks::load(&paths).works_here(&me));
        assert_eq!(broad_unanswered(&paths, &me, Some(&me)), None);
        let mut third = Projects::load(&paths);
        third.set_home(Some(me.clone()));
        assert_eq!(third.get(&home_project.id).unwrap().broad, None);
        // Another process's answer is read on refresh.
        let mut other = Projects::load(&paths);
        other.set_home(Some(me.clone()));
        let desktop = me.join("Desktop");
        std::fs::create_dir_all(&desktop).unwrap();
        let d = other.add(&desktop).unwrap();
        assert_eq!(d.broad, Some(Broad::Wide));
        Acks::load(&paths).work_here(&desktop).unwrap();
        other.refresh();
        assert_eq!(other.get(&d.id).unwrap().broad, None);
        let _ = std::fs::remove_dir_all(&root);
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
            work_here: None,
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
