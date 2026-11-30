//! Skills: folders with a `SKILL.md` whose front matter names and describes them
//! (plan-frontier 3.3). They are found in `<config>/skills` and, in a trusted project
//! only, in `.low/skills`. The system prompt lists one line per skill (the index, fixed
//! per epoch) and the read-only `skill` tool returns a body as a tool result, so loading
//! one is append-only.
//!
//! A skill's body is untrusted text, like a hook or a memory file: it is read only from
//! the user's own config folder and from projects the user trusts.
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

/// The skills a session of `profile` offers: those it names, or every one when it names
/// none.
pub fn for_profile(skills: &[Skill], profile: &crate::profiles::ProfileSpec) -> Vec<Skill> {
    skills
        .iter()
        .filter(|s| profile.skills.is_empty() || profile.skills.contains(&s.info.name))
        .cloned()
        .collect()
}

/// The system prompt's index of `skills` (block B, fixed for the epoch): a heading and one
/// line each, in the order given (sorted by name). Empty when there are none.
pub fn index(skills: &[Skill]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut s = String::from(INDEX_HEAD);
    for skill in skills {
        let about = one_line(&skill.info.description);
        s.push_str("\n- ");
        s.push_str(&skill.info.name);
        if !about.is_empty() {
            s.push_str(": ");
            s.push_str(&about);
        }
    }
    s
}

/// The index's first line.
pub const INDEX_HEAD: &str =
    "Skills: when a task matches one, load its instructions with the `skill` tool first.";

/// The longest description the index keeps, in characters.
const ABOUT_CHARS: usize = 200;

fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= ABOUT_CHARS {
        return line;
    }
    let cut: String = line.chars().take(ABOUT_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

/// A skill's instructions: its `SKILL.md` after the front matter.
pub fn body(skill: &Skill) -> std::io::Result<String> {
    let text = std::fs::read_to_string(&skill.body)?;
    Ok(strip_front_matter(&text).trim().to_string())
}

fn strip_front_matter(text: &str) -> &str {
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return text;
    };
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        at += line.len();
        if line.trim() == "---" {
            return &rest[at..];
        }
    }
    text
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
    fn the_index_is_one_sorted_line_each_and_empty_without_skills() {
        let (paths, cwd) = home("index");
        assert_eq!(index(&discover(&paths, &cwd, false)), "");
        let user = user_dir(&paths);
        skill(
            &user,
            "z",
            "---\nname: zebra\ndescription: Stripes\n  and more\n---\n",
        );
        skill(&user, "a", "---\nname: alpha\n---\nDo it.\n");
        let found = discover(&paths, &cwd, false);
        assert_eq!(
            index(&found),
            format!("{INDEX_HEAD}\n- alpha\n- zebra: Stripes")
        );
        assert_eq!(body(&found[0]).unwrap(), "Do it.");
        let profile = crate::profiles::ProfileSpec {
            skills: vec!["zebra".into()],
            ..Default::default()
        };
        let names: Vec<String> = for_profile(&found, &profile)
            .into_iter()
            .map(|s| s.info.name)
            .collect();
        assert_eq!(names, ["zebra"]);
    }

    #[test]
    fn a_body_without_front_matter_is_whole() {
        assert_eq!(strip_front_matter("Just do it.\n"), "Just do it.\n");
        assert_eq!(strip_front_matter("---\nname: a\n---\nBody\n"), "Body\n");
        assert_eq!(strip_front_matter("---\nname: a\n"), "---\nname: a\n");
    }
}
