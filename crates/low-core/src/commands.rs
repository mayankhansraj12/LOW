//! User commands: slash commands written as Markdown files.
//!
//! They come from `<config>/commands/*.md`, and from `.low/commands/*.md` in trusted
//! folders. A file is optional front matter (`description`, `argument-hint`) and a body;
//! `/name args` sends the body with `$ARGUMENTS` replaced by `args`, or with `args`
//! appended when the body has no `$ARGUMENTS`. Built-in commands win over a file of the
//! same name: the frontends ask `low_view::slash` first.
//!
//! ```markdown
//! ---
//! description: review a file for bugs
//! argument-hint: <file>
//! ---
//! Review $ARGUMENTS for bugs. Say which lines, and why.
//! ```

use crate::config::Paths;
use std::path::{Path, PathBuf};

/// One user command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserCommand {
    /// With its slash: `/review`.
    pub name: String,
    /// `description` from the front matter, for help and completion.
    pub description: Option<String>,
    /// `argument-hint` from the front matter, e.g. `<file>`.
    pub argument_hint: Option<String>,
    /// What is sent, before the arguments go in.
    pub body: String,
    /// The file it was read from.
    pub file: PathBuf,
}

/// The user commands for a session in `cwd`: the user's own, then the folder's when
/// `trusted`, a folder's file winning over the user's of the same name. By name.
pub fn load(paths: &Paths, cwd: &Path, trusted: bool) -> Vec<UserCommand> {
    let mut out = read_dir(&paths.commands_dir());
    if trusted {
        for c in read_dir(&cwd.join(".low").join("commands")) {
            out.retain(|o| o.name != c.name);
            out.push(c);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Whether the folder's own commands may be used: the user said it is trusted
/// (`trust.toml`, or `projects.toml` before it).
pub fn folder_trusted(paths: &Paths, cwd: &Path) -> bool {
    let dir = low_types::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    crate::trust::Trust::load(paths)
        .decision(&dir)
        .unwrap_or_else(|| crate::project::Projects::load(paths).trusted(&dir))
}

/// [`load`], the folder's commands counting only when the user trusts it.
pub fn for_folder(paths: &Paths, cwd: &Path) -> Vec<UserCommand> {
    load(paths, cwd, folder_trusted(paths, cwd))
}

/// A name a command can have: what the file is called, without `.md`.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

fn read_dir(dir: &Path) -> Vec<UserCommand> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<UserCommand> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "md") && p.is_file())
        .filter_map(|file| {
            let name = file.file_stem()?.to_str()?.to_string();
            if !valid_name(&name) {
                return None;
            }
            let text = std::fs::read_to_string(&file).ok()?;
            Some(parse(&format!("/{name}"), &text, file))
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// A command file: front matter between `---` lines first, if there is any, of
/// `key: value` lines (quotes around a value are dropped), then the body.
fn parse(name: &str, text: &str, file: PathBuf) -> UserCommand {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut cmd = UserCommand {
        name: name.to_string(),
        description: None,
        argument_hint: None,
        body: text.trim().to_string(),
        file,
    };
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next().filter(|l| l.trim_end() == "---") else {
        return cmd;
    };
    let mut used = first.len();
    for line in lines {
        used += line.len();
        let line = line.trim_end();
        if line == "---" {
            cmd.body = text.get(used..).unwrap_or("").trim().to_string();
            return cmd;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
            .unwrap_or(value);
        let value = (!value.is_empty()).then(|| value.to_string());
        match key.trim() {
            "description" => cmd.description = value,
            "argument-hint" | "argument_hint" => cmd.argument_hint = value,
            _ => {}
        }
    }
    // No closing `---`: it was not front matter.
    cmd.description = None;
    cmd.argument_hint = None;
    cmd
}

/// What `line` sends when it names a user command: `None` when it names none (a message,
/// or a built-in command, which the caller tries first).
pub fn expand(cmds: &[UserCommand], line: &str) -> Option<String> {
    let line = line.trim();
    if !line.starts_with('/') || line.starts_with("//") {
        return None;
    }
    let (name, args) = match line.split_once(char::is_whitespace) {
        Some((n, a)) => (n, a.trim()),
        None => (line, ""),
    };
    let cmd = cmds.iter().find(|c| c.name == name)?;
    Some(if cmd.body.contains("$ARGUMENTS") {
        cmd.body.replace("$ARGUMENTS", args)
    } else if args.is_empty() {
        cmd.body.clone()
    } else {
        format!("{}\n\n{args}", cmd.body)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> (Paths, PathBuf) {
        let root = std::env::temp_dir().join(format!("low-commands-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| root.join("home")), None);
        let project = root.join("project");
        std::fs::create_dir_all(project.join(".low/commands")).unwrap();
        std::fs::create_dir_all(paths.commands_dir()).unwrap();
        (paths, project)
    }

    fn write(dir: &Path, name: &str, text: &str) {
        std::fs::write(dir.join(name), text).unwrap();
    }

    #[test]
    fn front_matter_gives_the_description_and_the_hint() {
        let c = parse(
            "/review",
            "---\ndescription: review a file for bugs\nargument-hint: \"<file>\"\nmodel: x\n---\n\nReview $ARGUMENTS.\n",
            PathBuf::from("review.md"),
        );
        assert_eq!(c.description.as_deref(), Some("review a file for bugs"));
        assert_eq!(c.argument_hint.as_deref(), Some("<file>"));
        assert_eq!(c.body, "Review $ARGUMENTS.");
        // No front matter: all of it is the body.
        let c = parse("/x", "Just do it.\n", PathBuf::new());
        assert_eq!((c.description, c.body.as_str()), (None, "Just do it."));
        // A `---` that never closes is no front matter.
        let c = parse("/x", "---\ndescription: y\nmore", PathBuf::new());
        assert_eq!(c.description, None);
        assert_eq!(c.body, "---\ndescription: y\nmore");
    }

    #[test]
    fn arguments_go_where_the_template_says_or_at_the_end() {
        let cmd = |name: &str, body: &str| UserCommand {
            name: name.into(),
            description: None,
            argument_hint: None,
            body: body.into(),
            file: PathBuf::new(),
        };
        let cmds = [
            cmd(
                "/review",
                "Review $ARGUMENTS for bugs; then $ARGUMENTS again.",
            ),
            cmd("/notes", "Draft the release notes."),
        ];
        assert_eq!(
            expand(&cmds, "/review src/lib.rs").as_deref(),
            Some("Review src/lib.rs for bugs; then src/lib.rs again.")
        );
        assert_eq!(
            expand(&cmds, "  /review  ").as_deref(),
            Some("Review  for bugs; then  again.")
        );
        assert_eq!(
            expand(&cmds, "/notes").as_deref(),
            Some("Draft the release notes.")
        );
        assert_eq!(
            expand(&cmds, "/notes since v0.1\nonly fixes").as_deref(),
            Some("Draft the release notes.\n\nsince v0.1\nonly fixes")
        );
        for other in ["/frob", "review", "//review", "hello /review", "/reviewer"] {
            assert_eq!(expand(&cmds, other), None, "{other}");
        }
    }

    #[test]
    fn a_folder_s_commands_count_only_when_it_is_trusted() {
        let (paths, project) = home("load");
        write(&paths.commands_dir(), "review.md", "Mine: $ARGUMENTS");
        write(
            &paths.commands_dir(),
            "notes.md",
            "---\ndescription: notes\n---\nNotes.",
        );
        write(&paths.commands_dir(), "readme.txt", "not a command");
        write(&paths.commands_dir(), "two words.md", "not a name");
        let folder = project.join(".low/commands");
        write(&folder, "review.md", "The project's: $ARGUMENTS");
        write(&folder, "deploy.md", "Deploy.");

        let names = |c: &[UserCommand]| c.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        let mine = load(&paths, &project, false);
        assert_eq!(names(&mine), ["/notes", "/review"]);
        assert_eq!(expand(&mine, "/review a").as_deref(), Some("Mine: a"));
        assert_eq!(mine[0].description.as_deref(), Some("notes"));

        let all = load(&paths, &project, true);
        assert_eq!(names(&all), ["/deploy", "/notes", "/review"]);
        assert_eq!(
            expand(&all, "/review a").as_deref(),
            Some("The project's: a")
        );

        // The folder is not trusted: with no answer recorded, its commands are ignored.
        assert!(!folder_trusted(&paths, &project));
        assert_eq!(names(&for_folder(&paths, &project)), ["/notes", "/review"]);
        assert_eq!(expand(&for_folder(&paths, &project), "/deploy"), None);
        let _ = std::fs::remove_dir_all(project.parent().unwrap());
    }
}
