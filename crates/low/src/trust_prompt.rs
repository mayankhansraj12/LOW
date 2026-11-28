//! The trust question before the terminal interface starts: a folder that is undecided and
//! has its own settings or commands, or a trusted one whose MCP servers or hooks changed
//! since (`Project::trust_pending`), asks "Trust this folder?", "No" by default, and the
//! answer goes to `trust.toml`. `low -p` never asks; an undecided folder stays untrusted,
//! and changed commands stay unused.

use low_core::config::Paths;
use low_core::trust::{self, Trust};
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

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
