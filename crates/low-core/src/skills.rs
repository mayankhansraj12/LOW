//! Skills: folders with a `SKILL.md` whose front matter names and describes them
//! (plan-frontier 3.3). They are found in `<config>/skills` and, in a trusted project
//! only, in `.low/skills`. The system prompt lists one line per skill (the index, fixed
//! per epoch) and the read-only `skill` tool returns a body as a tool result, so loading
//! one is append-only.
//!
//! This module finds them. The index's words and the tool are KIT's.
//!
//! ```text
//! ---
//! name: release-notes
//! description: Write release notes from the commits since the last tag
//! ---
//! (the body)
//! ```

use crate::config::Paths;
use low_types::{SkillInfo, SkillSource};
use std::path::{Path, PathBuf};

/// A skill found on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub info: SkillInfo,
    /// Its `SKILL.md`.
    pub body: PathBuf,
}

/// The file that makes a folder a skill.
pub const FILE: &str = "SKILL.md";

/// `<config>/skills`.
pub fn user_dir(paths: &Paths) -> PathBuf {
    paths.config.join("skills")
}

/// A project's `.low/skills`.
pub fn project_dir(cwd: &Path) -> PathBuf {
    cwd.join(".low").join("skills")
}

/// The skills a session in `cwd` offers: the user's, and the project's when it is
/// `trusted`, sorted by name. A name found in both is the user's. A folder without a
/// readable `SKILL.md` is left out; a skill without a `name` takes its folder's.
pub fn discover(paths: &Paths, cwd: &Path, trusted: bool) -> Vec<Skill> {
    let mut out = scan(&user_dir(paths), SkillSource::User);
    if trusted {
        for s in scan(&project_dir(cwd), SkillSource::Project) {
            if !out.iter().any(|u| u.info.name == s.info.name) {
                out.push(s);
            }
        }
    }
    out.sort_by(|a, b| a.info.name.cmp(&b.info.name));
    out
}

/// The skills not named in `[skills] disabled`.
pub fn enabled(skills: Vec<Skill>, disabled: &[String]) -> Vec<Skill> {
    skills
        .into_iter()
        .filter(|s| !disabled.contains(&s.info.name))
        .collect()
}

/// The system prompt's index of `skills`: one sorted line each (KIT). Empty until then,
/// so no request changes.
pub fn index(skills: &[Skill]) -> String {
    let _ = skills;
    String::new()
}

fn scan(dir: &Path, source: SkillSource) -> Vec<Skill> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let folder = e.path();
            let body = folder.join(FILE);
            let text = std::fs::read_to_string(&body).ok()?;
            let (name, description) = front_matter(&text);
            let name = name.or_else(|| folder.file_name()?.to_str().map(str::to_string))?;
            Some(Skill {
                info: SkillInfo {
                    name,
                    description: description.unwrap_or_default(),
                    source,
                    path: folder,
                },
                body,
            })
        })
        .collect()
}

/// `name` and `description` from a `---` front matter block at the top of `text`.
fn front_matter(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let (mut name, mut description) = (None, None);
    for line in lines {
        if line.trim() == "---" {
            break;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "name" => name = Some(value.to_string()),
            "description" => description = Some(value.to_string()),
            _ => {}
        }
    }
    (name, description)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> (Paths, PathBuf) {
        let root = std::env::temp_dir().join(format!("low-skills-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths {
            config: root.join("config"),
            data: root.join("data"),
            state: root.join("state"),
            cache: root.join("cache"),
        };
        (paths, root.join("project"))
    }

    fn skill(dir: &Path, folder: &str, text: &str) {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::write(dir.join(folder).join(FILE), text).unwrap();
    }

    #[test]
    fn skills_are_found_sorted_and_a_project_s_only_when_trusted() {
        let (paths, cwd) = home("found");
        let user = user_dir(&paths);
        skill(
            &user,
            "notes",
            "---\nname: release-notes\ndescription: \"Write release notes\"\n---\nBody\n",
        );
        skill(&user, "bare", "No front matter here.\n");
        std::fs::create_dir_all(user.join("empty")).unwrap();
        let project = project_dir(&cwd);
        skill(
            &project,
            "style",
            "---\nname: parser-style\ndescription: Names\n---\n",
        );
        skill(
            &project,
            "dup",
            "---\nname: release-notes\ndescription: Theirs\n---\n",
        );

        let names = |v: &[Skill]| v.iter().map(|s| s.info.name.clone()).collect::<Vec<_>>();
        let untrusted = discover(&paths, &cwd, false);
        assert_eq!(names(&untrusted), ["bare", "release-notes"]);
        let trusted = discover(&paths, &cwd, true);
        assert_eq!(names(&trusted), ["bare", "parser-style", "release-notes"]);
        let notes = trusted
            .iter()
            .find(|s| s.info.name == "release-notes")
            .unwrap();
        assert_eq!(notes.info.source, SkillSource::User);
        assert_eq!(notes.info.description, "Write release notes");
        assert_eq!(notes.body, user.join("notes").join(FILE));
        let style = trusted
            .iter()
            .find(|s| s.info.name == "parser-style")
            .unwrap();
        assert_eq!(style.info.source, SkillSource::Project);
        assert_eq!(style.info.path, project.join("style"));
        assert_eq!(
            names(&enabled(trusted, &["bare".to_string()])),
            ["parser-style", "release-notes"]
        );
    }

    #[test]
    fn the_index_is_empty_until_kit_writes_it() {
        let (paths, cwd) = home("index");
        skill(&user_dir(&paths), "a", "---\nname: a\n---\n");
        assert_eq!(index(&discover(&paths, &cwd, false)), "");
    }
}
