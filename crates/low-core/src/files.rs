//! A project's files for `@` completion: what the agent's own tools see of the folder,
//! `.gitignore`, the global and the repository's excludes honoured, hidden files and
//! symbolic links left out. The bridge's `complete.files` and the egui composer both
//! list them here.

use std::path::Path;

/// At most this many paths are listed per project.
pub const MAX_FILES: usize = 50_000;

/// A file or folder of a project.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProjectFile {
    /// Relative to the project, with `/` separators; folders end in `/`.
    pub path: String,
    pub dir: bool,
}

/// The files and folders under `root`, sorted by path, at most `max`. Ignored and hidden
/// files are left out, as the agent's tools leave them out. It reads the disk: call it
/// off the UI thread.
pub fn project_files(root: &Path, max: usize) -> Vec<ProjectFile> {
    let mut out = Vec::new();
    let walker = ignore::WalkBuilder::new(root)
        .hidden(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .parents(true)
        .follow_links(false)
        .build();
    for entry in walker.flatten() {
        if entry.depth() == 0 {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let dir = entry.file_type().is_some_and(|t| t.is_dir());
        let mut path = rel.to_string_lossy().replace('\\', "/");
        if dir {
            path.push('/');
        }
        out.push(ProjectFile { path, dir });
        if out.len() >= max {
            break;
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_and_hidden_files_are_left_out() {
        let dir = crate::tools::testutil::tempdir("files");
        let root = dir.as_path();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::write(root.join(".gitignore"), "target/\n*.log\n").unwrap();
        std::fs::write(root.join("src/lib.rs"), "").unwrap();
        std::fs::write(root.join("build.log"), "").unwrap();
        std::fs::write(root.join("target/debug/low"), "").unwrap();
        std::fs::write(root.join(".env"), "").unwrap();
        let paths: Vec<String> = project_files(root, MAX_FILES)
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(paths, ["src/", "src/lib.rs"]);
        assert_eq!(project_files(root, 1).len(), 1);
        std::fs::remove_dir_all(root).ok();
    }
}
