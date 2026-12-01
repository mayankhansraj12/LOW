//! Scratch folders (plan-frontier 3.3): a General or Research session without a project
//! works in a new folder under `<data>/scratch/`, which the apps list under "No project".
//!
//! A folder is named for the minute it was made, `20261130-1015`, with `-2`, `-3`, ...
//! when that name is taken; [`name`] gives the words the sidebar shows for it.

use crate::config::Paths;
use std::io;
use std::path::{Path, PathBuf};

/// Where scratch folders live.
pub fn root(paths: &Paths) -> PathBuf {
    paths.data.join("scratch")
}

/// Make a new, empty scratch folder and say where.
pub fn create(paths: &Paths) -> io::Result<PathBuf> {
    let stamp = jiff::ZonedDateTime::now()
        .strftime("%Y%m%d-%H%M")
        .to_string();
    create_in(&root(paths), &stamp)
}

/// A new scratch folder, listed in `projects.toml` as a trusted project flagged `scratch`
/// (so the apps show its sessions under "No project"): what the terminal's "Use a scratch
/// folder" starts in. The app's host makes its own through `Host::scratch_project`.
pub fn create_project(paths: &Paths) -> io::Result<low_types::Project> {
    let dir = create(paths)?;
    let mut projects = crate::project::Projects::load(paths);
    let p = projects.add(&dir)?;
    let flags = low_types::ProjectFlags {
        trusted: Some(true),
        scratch: Some(true),
        ..Default::default()
    };
    let (p, _) = projects
        .update(&p.id, &flags)
        .ok_or_else(|| io::Error::other("the scratch folder was not listed"))?;
    projects.save()?;
    Ok(p)
}

/// A new folder `stamp` (or `stamp-2`, ...) in `dir`; never one that is there already.
fn create_in(dir: &Path, stamp: &str) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for n in 1u32.. {
        let path = if n == 1 {
            dir.join(stamp)
        } else {
            dir.join(format!("{stamp}-{n}"))
        };
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!("there is always a free name")
}

/// The sidebar's name for scratch folder `dir`: "Scratch 30 Nov 10:15" (with " (2)" for
/// the second of that minute). `None` for a folder not named as [`create`] names them.
pub fn name(dir: &Path) -> Option<String> {
    let file = dir.file_name()?.to_str()?;
    let (stamp, n) = match file.get(13..) {
        Some("") => (file, None),
        Some(rest) => (
            &file[..13],
            Some(rest.strip_prefix('-')?.parse::<u32>().ok()?),
        ),
        None => return None,
    };
    let dt = jiff::civil::DateTime::strptime("%Y%m%d-%H%M", stamp).ok()?;
    let words = dt.strftime("Scratch %-d %b %H:%M").to_string();
    Some(match n {
        Some(n) => format!("{words} ({n})"),
        None => words,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_new_each_time_and_named_for_their_minute() {
        let home = std::env::temp_dir().join(format!(
            "low-scratch-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let a = create(&paths).unwrap();
        assert!(a.is_dir() && a.starts_with(root(&paths)));
        assert!(name(&a).unwrap().starts_with("Scratch "));

        let dir = root(&paths);
        let one = create_in(&dir, "20261130-1015").unwrap();
        let two = create_in(&dir, "20261130-1015").unwrap();
        assert_eq!(one, dir.join("20261130-1015"));
        assert_eq!(two, dir.join("20261130-1015-2"));
        assert_eq!(name(&one).as_deref(), Some("Scratch 30 Nov 10:15"));
        assert_eq!(name(&two).as_deref(), Some("Scratch 30 Nov 10:15 (2)"));
        assert_eq!(
            name(Path::new("/x/20260105-0907")).as_deref(),
            Some("Scratch 5 Jan 09:07")
        );
        for other in ["notes", "20261130-10", "20261130-1015-x", "20261340-1015"] {
            assert_eq!(name(&dir.join(other)), None, "{other}");
        }

        // The terminal's "Use a scratch folder": listed, trusted and flagged.
        let p = create_project(&paths).unwrap();
        assert!(p.scratch && p.trusted && p.broad.is_none());
        let listed = crate::project::Projects::load(&paths);
        assert!(listed.list().iter().any(|l| l.id == p.id && l.scratch));
        assert!(crate::trust::is_trusted(&paths, &p.path));
        let _ = std::fs::remove_dir_all(&home);
    }
}
