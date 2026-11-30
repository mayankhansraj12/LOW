//! Profiles: what a session is for (plan-frontier 3.3). A profile is an identity line, a
//! set of tools, a default mode, and the skills and memory files it brings. The built-in
//! ones are `code` (the default), `general` and `research`; the user's own live in
//! `<config>/profiles/<id>.toml`. A session's profile is chosen when it starts and is fixed
//! for the epoch.
//!
//! This module lists them. What a profile changes in the system prompt is
//! [`crate::prompt::build`]'s, in the tool list [`crate::tools::registry_for`]'s, and the
//! Research profile's one folder for notes is the permission engine's
//! ([`ProfileSpec::edits_only_in`]). `recall` and `skill` come with every profile.
//!
//! A user profile file:
//!
//! ```toml
//! name = "Writer"
//! about = "Drafts and edits prose in Markdown"
//! prompt = "LOW, a writing assistant that works on the documents in this folder"
//! default_mode = "accept-edits"
//! tools = ["read", "glob", "grep", "edit", "write", "todo", "ask"]
//! memory = ["STYLE.md"]
//! skills = ["release-notes"]
//! ```

use crate::config::Paths;
use low_types::{PermissionMode, ProfileInfo};
use serde::Deserialize;
use std::path::PathBuf;

/// The profile new sessions get when nothing chooses one (`[profiles] default`).
pub const DEFAULT: &str = "code";

/// A profile with what it brings beyond its listing. Named `ProfileSpec` because
/// `tools::Profile` (lean or full descriptions) already exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileSpec {
    pub info: ProfileInfo,
    /// The identity line of system block A; `None` keeps LOW's own (the built-ins').
    pub prompt: Option<String>,
    /// Extra memory files to read, relative to the session's folder.
    pub memory: Vec<String>,
    /// The skills it brings by name; empty is every skill found.
    pub skills: Vec<String>,
}

impl Default for ProfileSpec {
    /// The `code` profile.
    fn default() -> Self {
        builtin().remove(0)
    }
}

impl ProfileSpec {
    pub fn id(&self) -> &str {
        &self.info.id
    }

    /// Whether the profile offers the tool `name`: an empty list offers every tool.
    pub fn offers(&self, name: &str) -> bool {
        self.info.tools.is_empty() || self.info.tools.iter().any(|t| t == name)
    }

    /// The folder (relative to the session's) the profile's edits stay in, in every mode,
    /// and which it may write even in plan mode: `notes` for Research.
    pub fn edits_only_in(&self) -> Option<&'static str> {
        (self.info.builtin && self.id() == "research").then_some(NOTES)
    }
}

/// The folder the Research profile writes its notes in.
pub const NOTES: &str = "notes";

fn spec(info: ProfileInfo) -> ProfileSpec {
    ProfileSpec {
        info,
        prompt: None,
        memory: Vec::new(),
        skills: Vec::new(),
    }
}

/// The three built-in profiles, `code` first.
pub fn builtin() -> Vec<ProfileSpec> {
    let tools = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
    vec![
        spec(ProfileInfo {
            id: "code".into(),
            name: "Code".into(),
            about: "LOW, an AI coding assistant that works in the user's project".into(),
            builtin: true,
            default_mode: None,
            tools: Vec::new(),
        }),
        spec(ProfileInfo {
            id: "general".into(),
            name: "General".into(),
            about: "Works with the files in this folder: documents, data, notes and scripts".into(),
            builtin: true,
            default_mode: Some(PermissionMode::Ask),
            tools: Vec::new(),
        }),
        spec(ProfileInfo {
            id: "research".into(),
            name: "Research".into(),
            about: "Find, read, compare and cite".into(),
            builtin: true,
            default_mode: Some(PermissionMode::Plan),
            tools: tools(&[
                "read",
                "glob",
                "grep",
                "fetch",
                "web_search",
                "todo",
                "ask",
                "task",
                "write",
            ]),
        }),
    ]
}

/// A user profile file, as written.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ProfileFile {
    name: Option<String>,
    about: Option<String>,
    prompt: Option<String>,
    default_mode: Option<PermissionMode>,
    tools: Vec<String>,
    memory: Vec<String>,
    skills: Vec<String>,
}

/// `<config>/profiles`.
pub fn dir(paths: &Paths) -> PathBuf {
    paths.config.join("profiles")
}

/// An id a file may have: lower-case letters, digits and `-`, not a built-in's.
fn usable_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !builtin().iter().any(|p| p.id() == id)
}

/// The built-in profiles, then the user's sorted by id. A file that does not parse, or
/// whose name is not a usable id (or is a built-in's), is left out.
pub fn load(paths: &Paths) -> Vec<ProfileSpec> {
    let mut out = builtin();
    let mut user: Vec<ProfileSpec> = std::fs::read_dir(dir(paths))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "toml") {
                return None;
            }
            let id = path.file_stem()?.to_str()?.to_string();
            if !usable_id(&id) {
                return None;
            }
            let text = std::fs::read_to_string(&path).ok()?;
            let f: ProfileFile = toml::from_str(&text).ok()?;
            Some(ProfileSpec {
                info: ProfileInfo {
                    name: f
                        .name
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or(id.clone()),
                    about: f.about.unwrap_or_default(),
                    id,
                    builtin: false,
                    default_mode: f.default_mode,
                    tools: f.tools,
                },
                prompt: f.prompt.filter(|p| !p.trim().is_empty()),
                memory: f.memory,
                skills: f.skills,
            })
        })
        .collect();
    user.sort_by(|a, b| a.info.id.cmp(&b.info.id));
    out.extend(user);
    out
}

/// The profile `id`, built-in or the user's.
pub fn find(paths: &Paths, id: &str) -> Option<ProfileSpec> {
    load(paths).into_iter().find(|p| p.id() == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh LOW home for one test.
    fn paths(tag: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("low-profiles-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Paths {
            config: root.join("config"),
            data: root.join("data"),
            state: root.join("state"),
            cache: root.join("cache"),
        }
    }

    #[test]
    fn the_built_ins_come_first_with_code_the_default() {
        let b = builtin();
        let ids: Vec<&str> = b.iter().map(|p| p.id()).collect();
        assert_eq!(ids, ["code", "general", "research"]);
        assert!(b.iter().all(|p| p.info.builtin && p.prompt.is_none()));
        assert_eq!(ProfileSpec::default().id(), DEFAULT);
        assert_eq!(b[1].info.default_mode, Some(PermissionMode::Ask));
        assert!(b[2].info.tools.contains(&"web_search".to_string()));
        assert!(b[0].offers("bash") && b[1].offers("bash"));
        assert!(b[2].offers("write") && !b[2].offers("bash") && !b[2].offers("edit"));
        assert_eq!(
            b.iter().map(ProfileSpec::edits_only_in).collect::<Vec<_>>(),
            [None, None, Some(NOTES)]
        );
    }

    #[test]
    fn user_profiles_follow_sorted_and_bad_files_are_left_out() {
        let p = paths("user");
        let profiles = super::dir(&p);
        std::fs::create_dir_all(&profiles).unwrap();
        let write = |name: &str, text: &str| std::fs::write(profiles.join(name), text).unwrap();
        write(
            "writer.toml",
            "name = \"Writer\"\nabout = \"Prose\"\nprompt = \"LOW, a writer\"\ndefault_mode = \"accept-edits\"\ntools = [\"read\", \"edit\"]\nmemory = [\"STYLE.md\"]\n",
        );
        write("analyst.toml", "about = \"Numbers\"\n");
        write("broken.toml", "name = [\n");
        write("unknown-key.toml", "colour = \"red\"\n");
        write("code.toml", "name = \"Mine\"\n");
        write("Upper.toml", "name = \"Upper\"\n");
        write("notes.txt", "name = \"no\"\n");
        let all = load(&p);
        let ids: Vec<&str> = all.iter().map(|p| p.id()).collect();
        assert_eq!(ids, ["code", "general", "research", "analyst", "writer"]);
        let writer = find(&p, "writer").unwrap();
        assert_eq!(writer.info.name, "Writer");
        assert_eq!(writer.info.default_mode, Some(PermissionMode::AcceptEdits));
        assert_eq!(writer.prompt.as_deref(), Some("LOW, a writer"));
        assert_eq!(writer.memory, ["STYLE.md"]);
        assert!(!writer.info.builtin);
        assert_eq!(find(&p, "analyst").unwrap().info.name, "analyst");
        assert_eq!(find(&p, "code").unwrap(), ProfileSpec::default());
        assert!(find(&p, "broken").is_none());
    }

    #[test]
    fn no_profiles_folder_lists_the_built_ins() {
        assert_eq!(load(&paths("none")), builtin());
    }
}
