//! Confirmations: the projects where the user confirmed "Allow everything" once, so choosing
//! it there asks no more (plan 3.1.3, decision D6c; ui-spec 6.15).
//!
//! `acks.toml` (`Paths::acks_file`, in the state folder, outside config) keeps one line per
//! folder, by its canonical path, with the time it was confirmed in Unix seconds:
//!
//! ```toml
//! [allow_all]
//! "/Users/me/code/api-server" = 1795773600
//! ```
//!
//! A missing file has no confirmations, and so does one that does not parse; entries that
//! are not integers are skipped. Writing re-reads the file first, so a confirmation another
//! LOW process wrote meanwhile is kept. "Forget confirmations" (Settings › Permissions,
//! `permissions.forget_acks`) empties it.
//!
//! The confirmation lets the mode be chosen; it never chooses it. A session's engine
//! learns it through [`Acked`], a flag the host shares with every engine of the project
//! (`EngineConfig::allow_all_acked`), so a confirmation given while a session is open
//! applies to it at once, and forgetting takes it back.

use crate::config::Paths;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The table the Allow everything confirmations are kept in.
const ALLOW_ALL: &str = "allow_all";

/// The start of every `acks.toml` LOW writes.
const HEADER: &str = "# Projects where \"Allow everything\" was confirmed, with when (Unix seconds).\n\
                      # Choosing the mode there asks no more; it is never chosen by itself.\n\
                      # Settings > Permissions > \"Forget confirmations\" empties this file.\n\n";

/// The recorded confirmations, by canonical folder path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Acks {
    file: PathBuf,
    allow_all: BTreeMap<PathBuf, i64>,
}

/// The folder as confirmations are kept: canonical when it exists.
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

impl Acks {
    /// Read `acks.toml`; a missing file, or one that does not parse, has no confirmations.
    pub fn load(paths: &Paths) -> Acks {
        Self::load_file(paths.acks_file())
    }

    /// [`Acks::load`] from a file of its own (tests).
    pub fn load_file(file: PathBuf) -> Acks {
        let allow_all = std::fs::read_to_string(&file)
            .map(|t| read(&t))
            .unwrap_or_default();
        Acks { file, allow_all }
    }

    /// Whether Allow everything was confirmed in `folder`.
    pub fn acked(&self, folder: &Path) -> bool {
        self.allow_all.contains_key(folder) || self.allow_all.contains_key(&canonical(folder))
    }

    /// When Allow everything was confirmed in `folder`, in Unix seconds.
    pub fn acked_at(&self, folder: &Path) -> Option<i64> {
        self.allow_all
            .get(folder)
            .or_else(|| self.allow_all.get(&canonical(folder)))
            .copied()
    }

    /// Record that the user confirmed Allow everything in `folder`, and write the file.
    /// Confirming again keeps the first time.
    pub fn ack(&mut self, folder: &Path) -> std::io::Result<()> {
        self.ack_at(folder, jiff::Timestamp::now().as_second())
    }

    /// [`Acks::ack`] at a given time (tests).
    pub fn ack_at(&mut self, folder: &Path, at: i64) -> std::io::Result<()> {
        // What another process wrote is kept.
        if let Ok(text) = std::fs::read_to_string(&self.file) {
            for (path, when) in read(&text) {
                self.allow_all.entry(path).or_insert(when);
            }
        }
        self.allow_all.entry(canonical(folder)).or_insert(at);
        self.save()
    }

    /// Forget every confirmation ("Forget confirmations"), and write the file.
    pub fn forget_all(&mut self) -> std::io::Result<()> {
        self.allow_all.clear();
        self.save()
    }

    /// The folders with a confirmation, in path order.
    pub fn folders(&self) -> impl Iterator<Item = &Path> {
        self.allow_all.keys().map(PathBuf::as_path)
    }

    /// The file the confirmations are kept in.
    pub fn file(&self) -> &Path {
        &self.file
    }

    fn save(&self) -> std::io::Result<()> {
        #[derive(serde::Serialize)]
        struct Doc {
            allow_all: BTreeMap<String, i64>,
        }
        let doc = Doc {
            allow_all: self
                .allow_all
                .iter()
                .map(|(p, t)| (p.to_string_lossy().into_owned(), *t))
                .collect(),
        };
        let body = toml::to_string(&doc).map_err(std::io::Error::other)?;
        // An empty table still names itself, so the file reads as what it is.
        let body = if self.allow_all.is_empty() {
            format!("[{ALLOW_ALL}]\n")
        } else {
            body
        };
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.file.with_extension("toml.tmp");
        std::fs::write(&tmp, format!("{HEADER}{body}"))?;
        std::fs::rename(&tmp, &self.file)
    }
}

/// The confirmations in `acks.toml`'s text; entries that are not integers are skipped.
fn read(text: &str) -> BTreeMap<PathBuf, i64> {
    let Ok(doc) = toml::from_str::<toml::Table>(text) else {
        return BTreeMap::new();
    };
    doc.get(ALLOW_ALL)
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((PathBuf::from(k), v.as_integer()?)))
        .collect()
}

/// Whether Allow everything is confirmed for a session's project, shared between the host
/// and the engines of that project (`EngineConfig::allow_all_acked`): the engine reads it
/// when the mode is chosen, so a confirmation (or "Forget confirmations") given while the
/// session is open applies at once. Clones share one flag. The default is not confirmed.
#[derive(Clone, Debug, Default)]
pub struct Acked(Arc<AtomicBool>);

impl Acked {
    pub fn new(acked: bool) -> Self {
        Self(Arc::new(AtomicBool::new(acked)))
    }

    /// The flag for `folder` as `acks.toml` says now (the terminal, a headless run).
    pub fn of(paths: &Paths, folder: &Path) -> Self {
        Self::new(Acks::load(paths).acked(folder))
    }

    pub fn get(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    pub fn set(&self, acked: bool) {
        self.0.store(acked, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "low-acks-{}-{}",
            std::process::id(),
            fastrand::u64(..)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_missing_file_has_no_confirmations() {
        let dir = temp();
        let acks = Acks::load_file(dir.join("acks.toml"));
        assert!(!acks.acked(&dir));
        assert_eq!(acks.folders().count(), 0);
    }

    #[test]
    fn a_confirmation_is_kept_per_folder_and_read_back() {
        let dir = temp();
        let project = dir.join("api-server");
        let other = dir.join("website");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let file = dir.join("state").join("acks.toml");
        let mut acks = Acks::load_file(file.clone());
        acks.ack_at(&project, 1_795_773_600).unwrap();
        assert!(acks.acked(&project));
        assert!(!acks.acked(&other));
        // Confirming again keeps the first time.
        acks.ack_at(&project, 1_795_800_000).unwrap();
        let again = Acks::load_file(file.clone());
        assert!(again.acked(&project));
        assert!(!again.acked(&other));
        assert_eq!(again.acked_at(&project), Some(1_795_773_600));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("# Projects where \"Allow everything\""));
        assert!(text.contains("[allow_all]"));
    }

    #[test]
    fn a_confirmation_another_process_wrote_is_kept() {
        let dir = temp();
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let file = dir.join("acks.toml");
        let mut first = Acks::load_file(file.clone());
        let mut second = Acks::load_file(file.clone());
        first.ack_at(&a, 1).unwrap();
        second.ack_at(&b, 2).unwrap();
        let both = Acks::load_file(file);
        assert!(both.acked(&a) && both.acked(&b));
    }

    #[test]
    fn forgetting_empties_the_file() {
        let dir = temp();
        let file = dir.join("acks.toml");
        let mut acks = Acks::load_file(file.clone());
        acks.ack_at(&dir, 1).unwrap();
        acks.forget_all().unwrap();
        assert!(!acks.acked(&dir));
        let back = Acks::load_file(file.clone());
        assert!(!back.acked(&dir));
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("[allow_all]")
        );
    }

    #[test]
    fn a_file_that_does_not_parse_has_no_confirmations() {
        let dir = temp();
        let file = dir.join("acks.toml");
        std::fs::write(&file, "[allow_all\n\"/x\" = 1").unwrap();
        assert!(!Acks::load_file(file.clone()).acked(Path::new("/x")));
        std::fs::write(&file, "[allow_all]\n\"/x\" = \"yes\"\n\"/y\" = 3\n").unwrap();
        let acks = Acks::load_file(file);
        assert!(!acks.acked(Path::new("/x")));
        assert!(acks.acked(Path::new("/y")));
    }

    #[test]
    fn the_shared_flag_is_one_flag() {
        let flag = Acked::default();
        let engine = flag.clone();
        assert!(!engine.get());
        flag.set(true);
        assert!(engine.get());
    }
}
