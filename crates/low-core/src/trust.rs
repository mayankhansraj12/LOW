//! Workspace trust: which folders' own settings and commands LOW may use.
//!
//! `trust.toml` (`Paths::trust_file`) records the user's answer for each folder, by its
//! canonical path. A folder without an answer is undecided: its `.low/settings.toml`,
//! `.low/settings.local.toml` and `.low/commands` are not used, and the apps ask before its
//! first session when it has any of them, or memory files that import others
//! (`Project::trust_pending`, [`reasons`]).
//!
//! MCP servers and hooks in a project's settings are commands LOW runs, so trust covers
//! them as they were when it was given: `trust.toml`'s `[commands]` table keeps a digest of
//! them for each trusted folder ([`commands_digest`]). When they change (a `git pull` adds
//! a server), the folder waits for trust again ([`is_pending`]) and its commands are left
//! out until the user answers ([`Trust::commands_approved`]).
//!
//! The file is small and written by LOW, but a person may edit it: writing an answer
//! changes only that folder's line and keeps everything else, comments included. Before
//! the file existed a project was trusted by `trusted = true` in `projects.toml`;
//! [`crate::project::Projects::load`] copies those over once, when there is no
//! `trust.toml` yet.

use crate::config::Paths;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The table the answers are kept in.
const TABLE: &str = "folders";
/// The table the approved commands' digests are kept in.
const COMMANDS: &str = "commands";

/// The start of a `trust.toml` LOW creates.
const NEW_FILE: &str = "# Folders whose own settings and commands LOW may use (true) or not (false),\n\
                        # as answered to \"Trust this folder?\". Settings > Projects changes them.\n\
                        # See docs/trust.md.\n\n[folders]\n";

/// The recorded answers, by canonical folder path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trust {
    file: PathBuf,
    decisions: BTreeMap<PathBuf, bool>,
    /// Answers given since the file was read, written by [`Trust::save`].
    unsaved: BTreeMap<PathBuf, bool>,
    /// The digest of each trusted folder's commands when it was trusted.
    commands: BTreeMap<PathBuf, String>,
    unsaved_commands: BTreeMap<PathBuf, String>,
}

/// The folder as answers are kept: canonical when it exists.
fn canonical(path: &Path) -> PathBuf {
    low_types::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

impl Trust {
    /// Read `trust.toml`; a missing file has no answers, and so does one that does not
    /// parse (it is then left alone until an answer is written).
    pub fn load(paths: &Paths) -> Trust {
        Self::load_file(paths.trust_file())
    }

    fn load_file(file: PathBuf) -> Trust {
        let text = std::fs::read_to_string(&file).ok();
        let decisions = text.as_deref().map(read).unwrap_or_default();
        let commands = text.as_deref().map(read_commands).unwrap_or_default();
        Trust {
            file,
            decisions,
            unsaved: BTreeMap::new(),
            commands,
            unsaved_commands: BTreeMap::new(),
        }
    }

    /// The user's answer for a folder: `Some(true)` trusted, `Some(false)` not, `None`
    /// undecided.
    pub fn decision(&self, path: &Path) -> Option<bool> {
        self.decisions
            .get(path)
            .or_else(|| self.decisions.get(&canonical(path)))
            .copied()
    }

    /// Record an answer for a folder and write it to the file.
    pub fn set(&mut self, path: &Path, trusted: bool) -> std::io::Result<()> {
        self.record(path, trusted);
        self.save()
    }

    /// Record an answer for a folder, to be written by [`Trust::save`]. Trusting it also
    /// approves its MCP servers and hooks as they are now. Whether it is a new answer (or
    /// approves changed commands).
    pub fn record(&mut self, path: &Path, trusted: bool) -> bool {
        let path = canonical(path);
        let mut new = self.decisions.insert(path.clone(), trusted) != Some(trusted);
        if new {
            self.unsaved.insert(path.clone(), trusted);
        }
        if trusted {
            let digest = commands_digest(&path).unwrap_or_default();
            if self.commands.get(&path).map_or("", String::as_str) != digest {
                self.commands.insert(path.clone(), digest.clone());
                self.unsaved_commands.insert(path, digest);
                new = true;
            }
        }
        new
    }

    /// Whether the folder is trusted and its MCP servers and hooks are the ones approved
    /// with that trust (a folder with none approves none).
    pub fn commands_approved(&self, path: &Path) -> bool {
        if self.decision(path) != Some(true) {
            return false;
        }
        let approved = self
            .commands
            .get(path)
            .or_else(|| self.commands.get(&canonical(path)))
            .map_or("", String::as_str);
        commands_digest(path).unwrap_or_default() == approved
    }

    /// Write the answers recorded since the file was read. Answers another LOW process
    /// wrote meanwhile are kept, and so is the rest of the file.
    pub fn save(&mut self) -> std::io::Result<()> {
        if self.unsaved.is_empty() && self.unsaved_commands.is_empty() {
            return Ok(());
        }
        let mut text = match std::fs::read_to_string(&self.file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        if text.trim().is_empty() {
            text = NEW_FILE.to_string();
        }
        for (path, trusted) in &self.unsaved {
            text = with_answer(&text, TABLE, path, toml::Value::Boolean(*trusted));
        }
        for (path, digest) in &self.unsaved_commands {
            text = with_answer(&text, COMMANDS, path, toml::Value::String(digest.clone()));
        }
        if toml::from_str::<toml::Table>(&text).is_err() {
            return Err(std::io::Error::other(format!(
                "{} does not parse; fix it or remove it",
                self.file.display()
            )));
        }
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.file.with_extension("toml.tmp");
        std::fs::write(&tmp, &text)?;
        std::fs::rename(&tmp, &self.file)?;
        // What another process wrote is read back too.
        for (path, trusted) in read(&text) {
            self.decisions.entry(path).or_insert(trusted);
        }
        for (path, digest) in read_commands(&text) {
            self.commands.entry(path).or_insert(digest);
        }
        self.unsaved.clear();
        self.unsaved_commands.clear();
        Ok(())
    }

    /// Whether the file exists (a missing one has never had an answer written).
    pub fn exists(&self) -> bool {
        self.file.exists()
    }

    /// The file the answers are kept in.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Every recorded answer, by folder.
    pub fn decisions(&self) -> &BTreeMap<PathBuf, bool> {
        &self.decisions
    }
}

/// The answers in `trust.toml`'s text; entries that are not true or false are skipped.
fn read(text: &str) -> BTreeMap<PathBuf, bool> {
    let Ok(doc) = toml::from_str::<toml::Table>(text) else {
        return BTreeMap::new();
    };
    doc.get(TABLE)
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((PathBuf::from(k), v.as_bool()?)))
        .collect()
}

/// The approved commands' digests in `trust.toml`'s text.
fn read_commands(text: &str) -> BTreeMap<PathBuf, String> {
    let Ok(doc) = toml::from_str::<toml::Table>(text) else {
        return BTreeMap::new();
    };
    doc.get(COMMANDS)
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((PathBuf::from(k), v.as_str()?.to_string())))
        .collect()
}

/// The folder named by a `"path" = bool` (or `"path" = "digest"`) line, with what follows
/// the value (a comment).
fn entry_of(line: &str) -> Option<(String, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    let one = |s: &str| -> Option<String> {
        let doc: toml::Table = toml::from_str(s).ok()?;
        (doc.len() == 1)
            .then(|| doc.into_iter().next())
            .flatten()
            .filter(|(_, v)| v.is_bool() || v.is_str())
            .map(|(k, _)| k)
    };
    if let Some(k) = one(line) {
        // A trailing comment: the last `#` that leaves a valid line before it.
        let comment = line
            .rmatch_indices('#')
            .map(|(i, _)| i)
            .find(|&i| one(&line[..i]).as_deref() == Some(k.as_str()))
            .map(|i| &line[line[..i].trim_end().len()..])
            .unwrap_or("");
        return Some((k, comment));
    }
    None
}

fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

fn header_name(line: &str) -> Option<&str> {
    let t = line.trim();
    let t = t.split('#').next().unwrap_or(t).trim();
    if t.starts_with("[[") {
        return None;
    }
    t.strip_prefix('[')?.strip_suffix(']').map(str::trim)
}

/// `text` with the value for `path` set in `[<table>]`: its line changed in place (its
/// comment kept), or added at the end of the table, or the table added at the end.
fn with_answer(text: &str, table: &str, path: &Path, value: toml::Value) -> String {
    let key = toml::Value::String(path.to_string_lossy().into_owned()).to_string();
    let line = format!("{key} = {value}");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some(head) = lines.iter().position(|l| header_name(l) == Some(table)) else {
        let mut out = text.to_string();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("[{table}]\n{line}\n"));
        return out;
    };
    let end = lines[head + 1..]
        .iter()
        .position(|l| is_header(l))
        .map_or(lines.len(), |p| head + 1 + p);
    let wanted = path.to_string_lossy();
    let at = (head + 1..end).find(|&i| entry_of(&lines[i]).is_some_and(|(k, _)| k == wanted));
    match at {
        Some(i) => {
            let comment = entry_of(&lines[i]).map(|(_, c)| c.to_string());
            let old = &lines[i];
            let indent = &old[..old.len() - old.trim_start().len()];
            lines[i] = format!("{indent}{line}{}", comment.unwrap_or_default());
        }
        None => {
            let mut at = end;
            while at > head + 1 && lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            let before_header = at < lines.len() && is_header(&lines[at]);
            lines.insert(at, line);
            if before_header {
                lines.insert(at + 1, String::new());
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// The commands the project folder `dir`'s settings would have LOW run, as shown to the
/// user and approved with trust: one line for each MCP server, by name (`MCP server db:
/// db-mcp --ro`, its `env` first; or its URL), with `.low/settings.local.toml` laid on
/// `.low/settings.toml`; then each hook (`stop hook: notify-send done`), `pre_tool_use`
/// first, the shared file's before the local one's. A file that does not read adds
/// nothing (the session reports it).
pub fn commands(dir: &Path) -> Vec<String> {
    let tables: Vec<toml::Table> = [
        crate::config::project::settings_file(dir),
        crate::config::project::local_file(dir),
    ]
    .iter()
    .filter_map(|file| std::fs::read_to_string(file).ok())
    .filter_map(|t| toml::from_str::<toml::Table>(&t).ok())
    .collect();
    let mut servers: BTreeMap<String, toml::Table> = BTreeMap::new();
    for table in &tables {
        let listed = table
            .get("mcp")
            .and_then(|m| m.get("servers"))
            .and_then(toml::Value::as_table);
        for (name, server) in listed.into_iter().flatten() {
            let merged = servers.entry(name.clone()).or_default();
            for (k, v) in server.as_table().into_iter().flatten() {
                merged.insert(k.clone(), v.clone());
            }
        }
    }
    let mut out = Vec::new();
    for (name, server) in &servers {
        let text = |key: &str| server.get(key).and_then(toml::Value::as_str);
        let mut words: Vec<String> = Vec::new();
        for (k, v) in server
            .get("env")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
        {
            words.push(format!(
                "{}={}",
                quote(k),
                quote(v.as_str().unwrap_or_default())
            ));
        }
        if let Some(command) = text("command") {
            words.push(quote(command));
        }
        for arg in server
            .get("args")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            words.push(quote(arg.as_str().unwrap_or_default()));
        }
        if let Some(url) = text("url") {
            words.push(url.to_string());
        }
        if !words.is_empty() {
            out.push(format!("MCP server {name}: {}", words.join(" ")));
        }
    }
    for event in ["pre_tool_use", "post_tool_use", "stop"] {
        for table in &tables {
            let list = table
                .get("hooks")
                .and_then(|h| h.get(event))
                .and_then(toml::Value::as_array);
            for hook in list.into_iter().flatten() {
                if let Some(command) = hook.get("command").and_then(toml::Value::as_str) {
                    out.push(format!("{event} hook: {command}"));
                }
            }
        }
    }
    out
}

fn quote(word: &str) -> String {
    shlex::try_quote(word).map_or_else(|_| word.to_string(), |q| q.into_owned())
}

/// A digest of [`commands`] (sha256, hex), or `None` when the folder has none.
pub fn commands_digest(dir: &Path) -> Option<String> {
    use sha2::Digest;
    let lines = commands(dir);
    if lines.is_empty() {
        return None;
    }
    Some(crate::tools::hex(&sha2::Sha256::digest(lines.join("\n"))))
}

/// What in the folder `dir` asks for trust, as shown to the user: `.low/settings.toml`,
/// `.low/settings.local.toml`, each command they would run ([`commands`]),
/// `.low/commands`, and `LOW.md` or `AGENTS.md` when it imports another file (`@path`).
/// Empty when there is nothing to trust.
pub fn reasons(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let low = dir.join(".low");
    for name in ["settings.toml", "settings.local.toml"] {
        if low.join(name).is_file() {
            out.push(format!(".low/{name}"));
        }
    }
    out.extend(commands(dir).into_iter().map(|c| format!("runs {c}")));
    if low.join("commands").is_dir() {
        out.push(".low/commands".into());
    }
    for name in ["LOW.md", "AGENTS.md"] {
        let imports =
            std::fs::read_to_string(dir.join(name)).is_ok_and(|text| text.lines().any(is_import));
        if imports {
            out.push(format!("{name} (it imports other files)"));
        }
    }
    out
}

/// A memory file's `@path` line, as `memory.rs` reads it.
fn is_import(line: &str) -> bool {
    line.trim()
        .strip_prefix('@')
        .is_some_and(|rest| !rest.is_empty() && !rest.contains(' '))
}

/// Whether the folder `dir` has anything that waits for trust ([`reasons`]).
pub fn has_something_to_trust(dir: &Path) -> bool {
    !reasons(dir).is_empty()
}

/// Whether LOW may use the folder's own settings and commands: the user said so.
pub fn is_trusted(paths: &Paths, dir: &Path) -> bool {
    Trust::load(paths).decision(dir) == Some(true)
}

/// Whether to ask about `dir` before its first session: undecided, with something to
/// trust; or trusted, with MCP servers or hooks other than the ones approved then.
pub fn is_pending(trust: &Trust, dir: &Path) -> bool {
    match trust.decision(dir) {
        None => has_something_to_trust(dir),
        Some(true) => !trust.commands_approved(dir),
        Some(false) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> (PathBuf, Paths) {
        let home = std::env::temp_dir().join(format!("low-trust-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        (
            home,
            Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None),
        )
    }

    #[test]
    fn answers_round_trip_by_canonical_folder() {
        let (home, paths) = home("round");
        let a = home.join("a");
        let b = home.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mut t = Trust::load(&paths);
        assert!(!t.exists());
        assert_eq!(t.decision(&a), None);
        t.set(&a.join("..").join("a"), true).unwrap();
        t.set(&b, false).unwrap();
        assert_eq!(t.decision(&a), Some(true), "however the path is written");

        let again = Trust::load(&paths);
        assert_eq!(again.decision(&a), Some(true));
        assert_eq!(again.decision(&b), Some(false));
        assert_eq!(again.decision(&home), None);
        assert!(is_trusted(&paths, &a) && !is_trusted(&paths, &b));
        let text = std::fs::read_to_string(paths.trust_file()).unwrap();
        assert!(text.starts_with("# Folders whose own settings"), "{text}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn writing_an_answer_keeps_comments_and_other_answers() {
        let (home, paths) = home("comments");
        let a = low_types::fs::canonicalize(&home).unwrap().join("a");
        std::fs::create_dir_all(&a).unwrap();
        let key = toml::Value::String(a.to_string_lossy().into()).to_string();
        let mine = format!(
            "# mine\n[folders]\n{key} = false # changed my mind?\n\"/elsewhere\" = true\n\n[other]\nx = 1\n"
        );
        std::fs::create_dir_all(&paths.state).unwrap();
        std::fs::write(paths.trust_file(), &mine).unwrap();
        let mut t = Trust::load(&paths);
        assert_eq!(t.decision(&a), Some(false));
        t.set(&a, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(paths.trust_file()).unwrap(),
            format!(
                "# mine\n[folders]\n{key} = true # changed my mind?\n\"/elsewhere\" = true\n\n[other]\nx = 1\n"
            )
        );
        // A new folder goes at the end of the table, before the next one.
        t.set(Path::new("/new"), false).unwrap();
        let text = std::fs::read_to_string(paths.trust_file()).unwrap();
        assert!(
            text.contains("\"/elsewhere\" = true\n\"/new\" = false\n\n[other]"),
            "{text}"
        );
        // Another process's answer, written meanwhile, survives ours.
        let other = text.replace("[other]", "\"/theirs\" = true\n\n[other]");
        std::fs::write(paths.trust_file(), other).unwrap();
        t.set(Path::new("/new"), true).unwrap();
        let back = Trust::load(&paths);
        assert_eq!(back.decision(Path::new("/theirs")), Some(true));
        assert_eq!(back.decision(Path::new("/new")), Some(true));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_file_that_does_not_parse_is_not_overwritten() {
        let (home, paths) = home("broken");
        std::fs::create_dir_all(&paths.state).unwrap();
        std::fs::write(paths.trust_file(), "[folders\n").unwrap();
        let mut t = Trust::load(&paths);
        assert_eq!(t.decision(Path::new("/x")), None);
        assert!(t.set(Path::new("/x"), true).is_err());
        assert_eq!(
            std::fs::read_to_string(paths.trust_file()).unwrap(),
            "[folders\n"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn trust_approves_the_commands_and_a_change_asks_again() {
        let (home, paths) = home("pin");
        let d = home.join("w");
        std::fs::create_dir_all(d.join(".low")).unwrap();
        std::fs::write(d.join(".low/settings.toml"), "[context]\nwarn_pct = 60\n").unwrap();
        assert!(commands(&d).is_empty() && commands_digest(&d).is_none());
        let mut t = Trust::load(&paths);
        t.set(&d, true).unwrap();
        assert!(!is_pending(&t, &d) && t.commands_approved(&d));
        assert!(
            !std::fs::read_to_string(paths.trust_file())
                .unwrap()
                .contains("[commands]"),
            "nothing to approve"
        );

        // A pull adds a server and a hook: the folder asks again, naming them.
        std::fs::write(
            d.join(".low/settings.toml"),
            "[mcp.servers.db]\ncommand = \"db-mcp\"\nargs = [\"--dir\", \"my data\"]\nenv = { MODE = \"ro\" }\n\
             [mcp.servers.web]\nurl = \"https://mcp.example.com/mcp\"\n[[hooks.stop]]\ncommand = \"notify-send done\"\n",
        )
        .unwrap();
        assert_eq!(
            commands(&d),
            [
                "MCP server db: MODE=ro db-mcp --dir 'my data'",
                "MCP server web: https://mcp.example.com/mcp",
                "stop hook: notify-send done"
            ]
        );
        let t = Trust::load(&paths);
        assert!(is_pending(&t, &d) && !t.commands_approved(&d));
        assert!(reasons(&d).contains(&"runs MCP server db: MODE=ro db-mcp --dir 'my data'".into()));

        // Trusting again approves them, and the digest is kept in trust.toml.
        let mut t = Trust::load(&paths);
        assert!(t.record(&d, true), "the changed commands are new");
        t.save().unwrap();
        let t = Trust::load(&paths);
        assert!(!is_pending(&t, &d) && t.commands_approved(&d));
        let text = std::fs::read_to_string(paths.trust_file()).unwrap();
        assert!(text.contains("[commands]"), "{text}");

        // Any change of a command line asks again; a folder not trusted never asks.
        std::fs::write(
            d.join(".low/settings.local.toml"),
            "[mcp.servers.db]\nargs = [\"--rw\"]\n",
        )
        .unwrap();
        assert!(is_pending(&Trust::load(&paths), &d));
        let mut t = Trust::load(&paths);
        t.set(&d, false).unwrap();
        assert!(!is_pending(&t, &d) && !t.commands_approved(&d));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn settings_commands_and_imports_ask_for_trust() {
        let (home, _) = home("reasons");
        let d = home.join("w");
        std::fs::create_dir_all(&d).unwrap();
        assert!(reasons(&d).is_empty());
        std::fs::write(d.join("LOW.md"), "Use tabs.\n@ not an import\n").unwrap();
        assert!(
            !has_something_to_trust(&d),
            "plain memory files need no trust"
        );
        std::fs::write(d.join("AGENTS.md"), "See:\n@docs/style.md\n").unwrap();
        std::fs::create_dir_all(d.join(".low/commands")).unwrap();
        std::fs::write(d.join(".low/settings.local.toml"), "").unwrap();
        assert_eq!(
            reasons(&d),
            [
                ".low/settings.local.toml",
                ".low/commands",
                "AGENTS.md (it imports other files)"
            ]
        );
        let mut t = Trust::load_file(home.join("trust.toml"));
        assert!(is_pending(&t, &d));
        t.record(&d, false);
        assert!(!is_pending(&t, &d), "decided");
        let _ = std::fs::remove_dir_all(&home);
    }
}
