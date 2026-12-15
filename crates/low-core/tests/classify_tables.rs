//! The classifier's tables as data: `tests/fixtures/classify/{posix,cmd,pwsh}.tsv`, each
//! a command line and what LOW makes of it (flags, cannot be undone, read-only, the rule
//! "this pattern" grants). Read on every OS: the dialects classify strings, so cmd and
//! PowerShell lines are checked on macOS and Linux too, against a fixed Windows
//! environment.
//!
//! Commands are classified, not run.

use low_core::permissions::{Classification, Dialect, classify_with};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Windows as a test sees it: the home folder `C:\Users\me`, the rest where it usually is.
fn windows_env(k: &str) -> Option<OsString> {
    let v = match k {
        "USERPROFILE" => r"C:\Users\me",
        "APPDATA" => r"C:\Users\me\AppData\Roaming",
        "LOCALAPPDATA" => r"C:\Users\me\AppData\Local",
        "TEMP" | "TMP" => r"C:\Users\me\AppData\Local\Temp",
        "SystemRoot" | "windir" => r"C:\Windows",
        "SystemDrive" => "C:",
        "ProgramFiles" => r"C:\Program Files",
        "ProgramFiles(x86)" => r"C:\Program Files (x86)",
        _ => return None,
    };
    Some(v.into())
}

fn fixture(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/classify")
        .join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// What a row of a table got wrong; empty when it holds.
fn check_row(row: &str, c: &Classification) -> Vec<String> {
    let cols: Vec<&str> = row.split('\t').collect();
    let [_, flags, undo, ro, rule] = cols[..] else {
        return vec![format!("not five columns: {row:?}")];
    };
    let mut bad = Vec::new();
    match flags {
        "-" if !c.risks.is_empty() => bad.push(format!("flags: want none, got {:?}", c.risks)),
        "*" if c.risks.is_empty() => bad.push("flags: want some, got none".into()),
        "-" | "*" => {}
        parts => {
            for part in parts.split('|') {
                if !c.risks.iter().any(|r| r.contains(part)) {
                    bad.push(format!("flags: want {part:?} in {:?}", c.risks));
                }
            }
        }
    }
    let yes = |s: &str| s == "yes";
    if yes(undo) != !c.irreversible.is_empty() {
        bad.push(format!(
            "cannot be undone: want {undo}, got {:?}",
            c.irreversible
        ));
    }
    if yes(ro) != c.read_only {
        bad.push(format!(
            "read-only: want {ro}, got {} (parts {:?})",
            c.read_only,
            c.segments
                .iter()
                .map(|s| (s.text.as_str(), s.read_only, s.neutral))
                .collect::<Vec<_>>()
        ));
    }
    match rule {
        "*" => {}
        "-" if !c.rules().is_empty() => bad.push(format!("rule: want none, got {:?}", c.rules())),
        "-" => {}
        want => {
            let want: Vec<&str> = want.split('|').collect();
            if c.rules() != want {
                bad.push(format!("rule: want {want:?}, got {:?}", c.rules()));
            }
        }
    }
    bad
}

fn run(name: &str, dialect: Dialect, workspace: &Path, env: &dyn Fn(&str) -> Option<OsString>) {
    let mut failed = Vec::new();
    let mut rows = 0;
    for row in fixture(name).lines() {
        if row.trim().is_empty() || row.starts_with('#') {
            continue;
        }
        rows += 1;
        let cmd = row
            .split('\t')
            .next()
            .unwrap_or("")
            .trim_end_matches(' ')
            .replace('↵', "\n");
        let c = classify_with(dialect, &cmd, workspace, None, env);
        let bad = check_row(row, &c);
        if !bad.is_empty() {
            failed.push(format!("{cmd:?}\n    {}", bad.join("\n    ")));
        }
    }
    assert!(rows > 30, "{name}: only {rows} rows");
    assert!(
        failed.is_empty(),
        "{name}: {} of {rows} rows differ:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

#[test]
fn the_cmd_table_holds() {
    run(
        "cmd.tsv",
        Dialect::Cmd,
        Path::new(r"C:\work\proj"),
        &windows_env,
    );
}

#[test]
fn the_powershell_table_holds() {
    run(
        "pwsh.tsv",
        Dialect::PowerShell,
        Path::new(r"C:\work\proj"),
        &windows_env,
    );
}

fn posix_workspace() -> PathBuf {
    let d = std::env::temp_dir().join(format!("low-classify-tables-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    low_types::fs::canonicalize(&d).unwrap()
}

#[test]
fn the_posix_table_holds() {
    run("posix.tsv", Dialect::Posix, &posix_workspace(), &|k| {
        std::env::var_os(k)
    });
}
