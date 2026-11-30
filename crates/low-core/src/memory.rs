//! Memory files: standing instructions loaded into the system prompt at epoch start.
//!
//! Order: global `<config>/LOW.md`; then from the git root down to the working directory,
//! the first of `LOW.md` / `AGENTS.md` (configurable) in each directory; then `LOW.local.md`;
//! then the files the session's profile names ([`load_with`]).
//! Lines of the form `@path` import another file (depth <= 3). In a folder the user has
//! not trusted ([`crate::trust`]) the folder's own files import nothing: their `@path`
//! lines stay as they are, so a cloned repository cannot pull other files of the computer
//! into the prompt. The global file is the user's own and always imports.

use crate::config::MemoryConfig;
use low_providers::tokens;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct MemoryFile {
    pub path: PathBuf,
    pub text: String,
    pub tokens: u32,
    pub truncated: bool,
}

fn git_root(cwd: &Path) -> Option<PathBuf> {
    cwd.ancestors()
        .find(|d| d.join(".git").exists())
        .map(Path::to_path_buf)
}

fn expand_imports(text: &str, base: &Path, depth: u32) -> String {
    if depth >= 3 {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix('@')
            && !rest.is_empty()
            && !rest.contains(' ')
        {
            let p = crate::tools::resolve(base, rest);
            if let Ok(inner) = std::fs::read_to_string(&p)
                && inner.len() < 256 * 1024
            {
                let dir = p.parent().unwrap_or(base).to_path_buf();
                out.push_str(&expand_imports(&inner, &dir, depth + 1));
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Candidate memory files, in load order.
pub fn discover(global: &Path, cwd: &Path, cfg: &MemoryConfig) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if global.is_file() {
        found.push(global.to_path_buf());
    }
    let root = git_root(cwd).unwrap_or_else(|| cwd.to_path_buf());
    let mut dirs: Vec<&Path> = cwd
        .ancestors()
        .take_while(|d| d.starts_with(&root))
        .collect();
    dirs.reverse();
    for d in dirs {
        if let Some(f) = cfg.files.iter().map(|n| d.join(n)).find(|p| p.is_file()) {
            found.push(f);
        }
    }
    let local = cwd.join("LOW.local.md");
    if local.is_file() {
        found.push(local);
    }
    found
}

/// Load memory files within a token budget (later files are truncated first... in order).
/// `trusted`: the folder is trusted, so its files' `@path` imports are followed.
pub fn load(
    global: &Path,
    cwd: &Path,
    cfg: &MemoryConfig,
    budget: u32,
    trusted: bool,
) -> Vec<MemoryFile> {
    load_with(global, cwd, cfg, budget, trusted, &[])
}

/// [`load`], then the files a profile names (`memory = ["STYLE.md"]`), relative to `cwd`
/// and inside it, each once. Like the folder's own files, they import only when trusted.
pub fn load_with(
    global: &Path,
    cwd: &Path,
    cfg: &MemoryConfig,
    budget: u32,
    trusted: bool,
    extra: &[String],
) -> Vec<MemoryFile> {
    let mut paths = discover(global, cwd, cfg);
    for name in extra {
        let p = crate::tools::resolve(cwd, name);
        if p.starts_with(cwd) && p.is_file() && !paths.contains(&p) {
            paths.push(p);
        }
    }
    let mut left = budget;
    let mut out = Vec::new();
    for path in paths {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let base = path.parent().unwrap_or(cwd).to_path_buf();
        let mut text = if trusted || path == global {
            expand_imports(&raw, &base, 0)
        } else {
            raw
        }
        .trim()
        .to_string();
        if text.is_empty() {
            continue;
        }
        let mut n = tokens::estimate(&text, tokens::DEFAULT_BYTES_PER_TOKEN);
        let mut truncated = false;
        if n > left {
            let keep = (left as f32 * tokens::DEFAULT_BYTES_PER_TOKEN) as usize;
            let cut = text
                .char_indices()
                .map(|(i, _)| i)
                .take_while(|&i| i <= keep)
                .last()
                .unwrap_or(0);
            text.truncate(cut);
            text.push_str("\n… [truncated to fit the memory budget]");
            n = left;
            truncated = true;
        }
        left = left.saturating_sub(n);
        out.push(MemoryFile {
            path,
            text,
            tokens: n,
            truncated,
        });
        if left == 0 {
            break;
        }
    }
    out
}

pub fn render(files: &[MemoryFile], cwd: &Path) -> String {
    if files.is_empty() {
        return String::new();
    }
    let mut s = String::from("Project instructions from memory files (follow them):\n");
    for f in files {
        let shown = crate::tools::display(&f.path, cwd);
        s.push_str(&format!(
            "<memory file=\"{shown}\">\n{}\n</memory>\n",
            f.text
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hierarchy_imports_and_budget() {
        let root = std::env::temp_dir().join(format!("low-mem-{}", std::process::id()));
        let sub = root.join("crates/app");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join("AGENTS.md"), "Use tabs.\n@docs/style.md\n").unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/style.md"), "Name things clearly.").unwrap();
        std::fs::write(sub.join("LOW.md"), "App crate rules.").unwrap();
        std::fs::write(sub.join("LOW.local.md"), "My local notes.").unwrap();
        let cfg = MemoryConfig::default();
        let files = load(&root.join("none.md"), &sub, &cfg, 2000, true);
        let names: Vec<String> = files
            .iter()
            .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["AGENTS.md", "LOW.md", "LOW.local.md"]);
        assert!(files[0].text.contains("Name things clearly."));
        let tiny = load(&root.join("none.md"), &sub, &cfg, 3, true);
        assert!(tiny[0].truncated);
        let r = render(&files, &sub);
        assert!(r.contains("<memory file=\"LOW.md\">"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_profile_s_files_come_last_once_and_only_from_the_folder() {
        let root = std::env::temp_dir().join(format!("low-mem-profile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("LOW.md"), "Rules.").unwrap();
        std::fs::write(root.join("docs/STYLE.md"), "Short sentences.").unwrap();
        let extra = ["docs/STYLE.md", "LOW.md", "../outside.md", "missing.md"].map(String::from);
        let files = load_with(
            &root.join("none.md"),
            &root,
            &MemoryConfig::default(),
            2000,
            false,
            &extra,
        );
        let names: Vec<String> = files
            .iter()
            .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["LOW.md", "STYLE.md"]);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_untrusted_folder_imports_nothing_but_the_global_file_does() {
        let root = std::env::temp_dir().join(format!("low-mem-trust-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("AGENTS.md"), "Use tabs.\n@docs/style.md\n").unwrap();
        std::fs::write(root.join("docs/style.md"), "Name things clearly.").unwrap();
        let global = root.join("global-LOW.md");
        std::fs::write(&global, "Be brief.\n@docs/style.md\n").unwrap();
        let cfg = MemoryConfig::default();
        let files = load(&global, &root, &cfg, 2000, false);
        assert_eq!(files.len(), 2);
        assert!(
            files[0].text.contains("Name things clearly."),
            "the user's own"
        );
        assert!(files[1].text.contains("@docs/style.md"), "kept as written");
        assert!(!files[1].text.contains("Name things clearly."));
        let trusted = load(&global, &root, &cfg, 2000, true);
        assert!(trusted[1].text.contains("Name things clearly."));
        std::fs::remove_dir_all(&root).ok();
    }
}
