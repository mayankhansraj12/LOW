//! The trust question before the terminal interface starts: a folder that is undecided and
//! has its own settings or commands, or a trusted one whose MCP servers or hooks changed
//! since (`Project::trust_pending`), asks "Trust this folder?", "No" by default, and the
//! answer goes to `trust.toml`. `low -p` never asks; an undecided folder stays untrusted,
//! and changed commands stay unused.
//!
//! Before it, a very broad folder (the home folder, `/`, the top-level Desktop, ...;
//! `low_core::project::broad`) asks where to work ([`ask_broad`]): "Use a scratch folder"
//! (the default), "Work here" (kept in `acks.toml`, so it is not asked again) or "Cancel".
//! `low -p` there goes on, and says so on stderr ([`print_note`]).

use low_core::config::Paths;
use low_core::project::{self, Broad};
use low_core::trust::{self, Trust};
use low_view::words;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

/// What the user chose about a very broad folder.
#[derive(Debug, PartialEq, Eq)]
pub enum BroadChoice {
    /// The folder is not broad, or "Work here" was chosen before: nothing was asked.
    NotAsked,
    /// "Use a scratch folder": the session starts in this new scratch folder.
    Scratch(PathBuf),
    /// "Work here": remembered, and the session starts in the folder.
    WorkHere,
    /// "Cancel": no session starts.
    Cancel,
}

/// The question's first line: "This is your home folder. LOW can read everything in it."
pub fn broad_question(kind: Broad) -> String {
    let title = match kind {
        Broad::Home => words::BROAD_HOME,
        Broad::Wide => words::BROAD_WIDE,
    };
    format!("{title} {}", words::BROAD_DETAIL)
}

/// Ask where to work when `cwd` is a very broad folder, before the terminal interface
/// starts. Asks only when someone is there to answer (stdin and stderr are terminals).
pub fn ask_broad(paths: &Paths, cwd: &Path) -> anyhow::Result<BroadChoice> {
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Ok(BroadChoice::NotAsked);
    }
    ask_broad_with(
        paths,
        cwd,
        std::env::home_dir().as_deref(),
        &mut std::io::stdin().lock(),
        &mut std::io::stderr(),
    )
}

/// [`ask_broad`] with the home folder, input and output given.
pub fn ask_broad_with(
    paths: &Paths,
    cwd: &Path,
    home: Option<&Path>,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> anyhow::Result<BroadChoice> {
    let Some(kind) = project::broad_unanswered(paths, cwd, home) else {
        return Ok(BroadChoice::NotAsked);
    };
    writeln!(out, "{}", broad_question(kind))?;
    writeln!(out, "  s  {} (default)", words::USE_SCRATCH)?;
    writeln!(out, "  w  {}", words::WORK_HERE)?;
    writeln!(out, "  c  {}", words::CANCEL)?;
    write!(out, "[S/w/c] ")?;
    out.flush()?;
    let choice = loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            // Nobody left to answer.
            writeln!(out)?;
            break BroadChoice::Cancel;
        }
        match line.trim().to_ascii_lowercase().as_str() {
            "" | "s" | "scratch" => {
                let p = low_core::scratch::create_project(paths)?;
                break BroadChoice::Scratch(p.path);
            }
            "w" | "work" | "work here" => break BroadChoice::WorkHere,
            "c" | "cancel" | "q" | "n" | "no" => break BroadChoice::Cancel,
            _ => {
                write!(out, "Type s, w or c: ")?;
                out.flush()?;
            }
        }
    };
    match &choice {
        BroadChoice::Scratch(dir) => {
            let path = Paths::pretty(dir);
            writeln!(
                out,
                "{}",
                words::fill(words::SCRATCH_STARTED, &[("path", &path)])
            )?;
        }
        BroadChoice::WorkHere => {
            low_core::acks::Acks::load(paths).work_here(cwd)?;
            let path = Paths::pretty(cwd);
            writeln!(
                out,
                "{}",
                words::fill(words::WORK_HERE_KEPT, &[("path", &path)])
            )?;
        }
        _ => {}
    }
    Ok(choice)
}

/// `low -p`'s line on stderr when `cwd` is a very broad folder nobody chose "Work here"
/// in: the run goes on, and says where it works.
pub fn print_note(paths: &Paths, cwd: &Path, home: Option<&Path>) -> Option<String> {
    let kind = project::broad_unanswered(paths, cwd, home)?;
    let template = match kind {
        Broad::Home => words::BROAD_PRINT_HOME,
        Broad::Wide => words::BROAD_PRINT_WIDE,
    };
    Some(words::fill(template, &[("path", &Paths::pretty(cwd))]))
}

/// Ask about `cwd` when it needs an answer, and record it. Asks only when someone is there
/// to answer (stdin and stderr are terminals).
pub fn ask(paths: &Paths, cwd: &Path) -> anyhow::Result<()> {
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Ok(());
    }
    ask_with(
        paths,
        cwd,
        &mut std::io::stdin().lock(),
        &mut std::io::stderr(),
    )?;
    Ok(())
}

/// [`ask`] with its input and output given. The answer recorded, or `None` when the folder
/// needed none.
pub fn ask_with(
    paths: &Paths,
    cwd: &Path,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> anyhow::Result<Option<bool>> {
    let mut t = Trust::load(paths);
    if !trust::is_pending(&t, cwd) {
        return Ok(None);
    }
    let reasons = trust::reasons(cwd);
    if reasons.is_empty() {
        return Ok(None);
    }
    if t.decision(cwd) == Some(true) {
        writeln!(
            out,
            "This folder's commands for LOW changed since you trusted it:"
        )?;
    } else {
        writeln!(out, "This folder has its own settings or commands for LOW:")?;
    }
    for r in &reasons {
        writeln!(out, "  {r}")?;
    }
    writeln!(
        out,
        "LOW uses them only in folders you trust, since anyone could have written them."
    )?;
    write!(out, "Trust {}? [y/N] ", Paths::pretty(cwd))?;
    out.flush()?;
    let mut line = String::new();
    input.read_line(&mut line)?;
    let yes = matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes");
    t.set(cwd, yes)?;
    if yes {
        writeln!(
            out,
            "Trusted. Settings › Projects in the app can change this."
        )?;
    } else {
        writeln!(
            out,
            "Not trusted: its settings and commands are not used. Settings › Projects in the app can change this."
        )?;
    }
    Ok(Some(yes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn home(tag: &str) -> (PathBuf, Paths) {
        let home = std::env::temp_dir().join(format!("low-trustq-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        (
            home,
            Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None),
        )
    }

    fn run(paths: &Paths, cwd: &Path, typed: &str) -> (Option<bool>, String) {
        let mut out = Vec::new();
        let got = ask_with(paths, cwd, &mut typed.as_bytes(), &mut out).unwrap();
        (got, String::from_utf8(out).unwrap())
    }

    #[test]
    fn asks_once_and_records_the_answer() {
        let (home, paths) = home("ask");
        let w = home.join("website");
        std::fs::create_dir_all(w.join(".low/commands")).unwrap();
        std::fs::write(w.join(".low/settings.toml"), "").unwrap();
        let (got, said) = run(&paths, &w, "\n");
        assert_eq!(got, Some(false), "No by default");
        assert!(
            said.contains(".low/settings.toml\n  .low/commands\n"),
            "{said}"
        );
        assert!(said.contains("[y/N]"), "{said}");
        assert_eq!(Trust::load(&paths).decision(&w), Some(false));
        assert!(!low_core::trust::is_trusted(&paths, &w));
        // Answered: not asked again.
        assert_eq!(run(&paths, &w, "y\n"), (None, String::new()));

        let other = home.join("other");
        std::fs::create_dir_all(other.join(".low")).unwrap();
        std::fs::write(other.join(".low/settings.local.toml"), "").unwrap();
        assert_eq!(run(&paths, &other, " Yes \n").0, Some(true));
        assert!(low_core::trust::is_trusted(&paths, &other));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn changed_commands_ask_again() {
        let (home, paths) = home("pinned");
        let w = home.join("app");
        std::fs::create_dir_all(w.join(".low")).unwrap();
        std::fs::write(w.join(".low/settings.toml"), "").unwrap();
        assert_eq!(run(&paths, &w, "y\n").0, Some(true));
        assert_eq!(run(&paths, &w, "y\n"), (None, String::new()));
        std::fs::write(
            w.join(".low/settings.toml"),
            "[[hooks.stop]]\ncommand = \"notify-send done\"\n",
        )
        .unwrap();
        let (got, said) = run(&paths, &w, "y\n");
        assert_eq!(got, Some(true));
        assert!(said.contains("changed since you trusted it"), "{said}");
        assert!(said.contains("runs stop hook: notify-send done"), "{said}");
        assert_eq!(run(&paths, &w, "y\n"), (None, String::new()), "approved");
        let _ = std::fs::remove_dir_all(&home);
    }

    fn broad(paths: &Paths, cwd: &Path, me: &Path, typed: &str) -> (BroadChoice, String) {
        let mut out = Vec::new();
        let got = ask_broad_with(paths, cwd, Some(me), &mut typed.as_bytes(), &mut out).unwrap();
        (got, String::from_utf8(out).unwrap())
    }

    #[test]
    fn the_home_folder_asks_and_a_scratch_folder_is_the_default() {
        let (root, paths) = home("broad-scratch");
        let me = root.join("me");
        std::fs::create_dir_all(&me).unwrap();
        let (got, said) = broad(&paths, &me, &me, "\n");
        assert!(
            said.starts_with(
                "This is your home folder. LOW can read everything in it.\n  \
                 s  Use a scratch folder (default)\n  w  Work here\n  c  Cancel\n[S/w/c] "
            ),
            "{said}"
        );
        let BroadChoice::Scratch(dir) = got else {
            panic!("{got:?}")
        };
        assert!(
            dir.is_dir()
                && dir
                    .starts_with(low_types::fs::canonicalize(paths.data.join("scratch")).unwrap())
        );
        assert!(said.contains("Working in a new scratch folder: "), "{said}");
        // Listed under "No project", trusted, and nothing remembered for the home folder.
        let listed = low_core::project::Projects::load(&paths);
        assert!(
            listed
                .list()
                .iter()
                .any(|p| p.path == dir && p.scratch && p.trusted)
        );
        assert!(!low_core::acks::Acks::load(&paths).works_here(&me));
        // Asked again next time; "s" says the same.
        assert!(matches!(
            broad(&paths, &me, &me, "s\n").0,
            BroadChoice::Scratch(_)
        ));
        // A very broad folder that is not the home folder.
        let desktop = me.join("Desktop");
        std::fs::create_dir_all(&desktop).unwrap();
        let (_, said) = broad(&paths, &desktop, &me, "c\n");
        assert!(
            said.starts_with("This is a very broad folder. LOW can read"),
            "{said}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn work_here_is_remembered_and_not_asked_again() {
        let (root, paths) = home("broad-work");
        let me = root.join("me");
        std::fs::create_dir_all(&me).unwrap();
        let (got, said) = broad(&paths, &me, &me, "nope\nw\n");
        assert_eq!(got, BroadChoice::WorkHere);
        assert!(said.contains("Type s, w or c: "), "{said}");
        assert!(
            said.contains("LOW won't ask about this folder again."),
            "{said}"
        );
        assert!(low_core::acks::Acks::load(&paths).works_here(&me));
        // Remembered: not asked, here or by `low -p`.
        assert_eq!(
            broad(&paths, &me, &me, "c\n"),
            (BroadChoice::NotAsked, String::new())
        );
        assert_eq!(print_note(&paths, &me, Some(&me)), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_starts_nothing_and_a_project_folder_is_not_asked_about() {
        let (root, paths) = home("broad-cancel");
        let me = root.join("me");
        let api = me.join("code/api");
        std::fs::create_dir_all(&api).unwrap();
        assert_eq!(broad(&paths, &me, &me, "c\n").0, BroadChoice::Cancel);
        // Input that ends is a cancel too.
        assert_eq!(broad(&paths, &me, &me, "").0, BroadChoice::Cancel);
        assert!(
            !paths.data.join("scratch").exists(),
            "no scratch folder made"
        );
        assert!(!low_core::acks::Acks::load(&paths).works_here(&me));
        assert_eq!(
            broad(&paths, &api, &me, "w\n"),
            (BroadChoice::NotAsked, String::new())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn print_says_it_works_in_the_home_folder() {
        let (root, paths) = home("broad-print");
        let me = root.join("me");
        std::fs::create_dir_all(me.join("code")).unwrap();
        let line = print_note(&paths, &me, Some(&me)).unwrap();
        assert!(
            line.starts_with("low: working in your home folder ("),
            "{line}"
        );
        assert!(line.ends_with("); LOW can read everything in it"), "{line}");
        assert!(
            print_note(&paths, Path::new("/"), Some(&me))
                .unwrap()
                .starts_with("low: working in a very broad folder (/)")
        );
        assert_eq!(print_note(&paths, &me.join("code"), Some(&me)), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_with_nothing_to_trust_is_not_asked_about() {
        let (home, paths) = home("nothing");
        let w = home.join("plain");
        std::fs::create_dir_all(&w).unwrap();
        std::fs::write(w.join("LOW.md"), "Use tabs.\n").unwrap();
        assert_eq!(run(&paths, &w, "y\n"), (None, String::new()));
        assert!(!paths.trust_file().exists());
        let _ = std::fs::remove_dir_all(&home);
    }
}
