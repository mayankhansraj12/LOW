//! `low settings list`, `get`, `set` and `unset` as a user runs them: the built binary, a
//! temporary `LOW_HOME`, no keychain and no network. Their exit codes (0 done, 1 refused,
//! 2 a wrong command line) and the words of their errors.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A temporary `LOW_HOME` with a folder to run in, removed when dropped.
struct Home {
    root: PathBuf,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Home {
    fn new(tag: &str) -> Home {
        let root = std::env::temp_dir().join(format!("low-set-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("work")).unwrap();
        Home { root }
    }

    fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    fn config(&self) -> PathBuf {
        self.root.join("config").join("config.toml")
    }

    /// `low settings ARGS` in the work folder.
    fn low(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_low"));
        cmd.arg("settings")
            .args(args)
            .current_dir(self.work())
            .env("LOW_HOME", &self.root)
            .env("LOW_KEYCHAIN", "off")
            // `NO_COLOR` would change the theme in effect.
            .env_remove("NO_COLOR")
            .env("PATH", self.root.join("nothing"));
        for var in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "OPENROUTER_API_KEY"] {
            cmd.env_remove(var);
        }
        cmd.output().unwrap()
    }
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

#[test]
fn list_prints_every_row_as_one_line_and_as_json() {
    let home = Home::new("list");
    let o = home.low(&["list"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let text = out(&o);
    assert!(
        text.lines()
            .any(|l| l == "Context › Warn at = 70 %  (default)  [context.warn_pct]"),
        "{text}"
    );
    assert!(!home.config().exists(), "list writes nothing");

    let o = home.low(&["list", "--json"]);
    assert_eq!(code(&o), 0);
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&o.stdout).unwrap();
    let ids: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/ui/settings-terminal.json");
    let fixture: serde_json::Value = serde_json::from_str(&read(&fixture)).unwrap();
    for id in fixture["rows"].as_object().unwrap().keys() {
        assert!(ids.contains(&id.as_str()), "{id} is not listed");
    }

    let o = home.low(&["list", "--section", "context"]);
    assert_eq!(code(&o), 0);
    assert!(
        out(&o).lines().all(|l| l.starts_with("Context › ")),
        "{}",
        out(&o)
    );

    let o = home.low(&["list", "--section", "nowhere"]);
    assert_eq!(code(&o), 2);
    assert!(
        err(&o).starts_with("low settings: no section is named nowhere. The sections: general,"),
        "{}",
        err(&o)
    );
}

#[test]
fn set_get_and_unset_keep_the_file_and_say_when_it_applies() {
    let home = Home::new("set");
    std::fs::create_dir_all(home.config().parent().unwrap()).unwrap();
    std::fs::write(
        home.config(),
        "# mine\n[context]\nwarn_pct = 80 # keep me\n",
    )
    .unwrap();

    let o = home.low(&["get", "context.warn_pct"]);
    assert_eq!((code(&o), out(&o).as_str()), (0, "80\n"));

    let o = home.low(&["set", "context.warn_pct", "60"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(
        out(&o).starts_with("context.warn_pct = 60  ("),
        "{}",
        out(&o)
    );
    assert!(out(&o).contains("It applies now."), "{}", out(&o));
    let file = read(&home.config());
    assert!(
        file.contains("# mine") && file.contains("warn_pct = 60"),
        "{file}"
    );
    assert_eq!(out(&home.low(&["get", "context.warn_pct"])), "60\n");

    let o = home.low(&["list", "--changed"]);
    assert_eq!(
        out(&o).lines().collect::<Vec<_>>(),
        ["Context › Warn at = 60 %  (your settings)  [context.warn_pct]"]
    );

    // Text stays text; a list is JSON.
    assert_eq!(code(&home.low(&["set", "default_model", "mock/demo"])), 0);
    assert_eq!(out(&home.low(&["get", "default_model"])), "mock/demo\n");
    let o = home.low(&["set", "permissions.allow", "[\"bash(ls)\"]"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert_eq!(
        out(&home.low(&["get", "permissions.allow"])),
        "[\"bash(ls)\"]\n"
    );

    let o = home.low(&["unset", "context.warn_pct"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(out(&o).starts_with("context.warn_pct taken out of "));
    assert_eq!(out(&home.low(&["get", "context.warn_pct"])), "70\n");
    assert!(read(&home.config()).contains("# mine"));
}

#[test]
fn a_write_the_schema_refuses_leaves_the_file_alone() {
    let home = Home::new("refuse");
    assert_eq!(code(&home.low(&["set", "context.warn_pct", "60"])), 0);
    let before = read(&home.config());

    let o = home.low(&["set", "context.nothing", "1"]);
    assert_eq!(code(&o), 1);
    assert_eq!(
        err(&o),
        "low settings: `context.nothing` is not a setting (the keys are those of config.toml, see docs/config.md)\n"
    );
    let o = home.low(&["set", "context.warn_pct", "lots"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).starts_with("low settings: "), "{}", err(&o));
    let o = home.low(&["set", "context", "1"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("is a table"), "{}", err(&o));
    assert_eq!(read(&home.config()), before, "nothing written");

    let o = home.low(&["get", "app.editor"]);
    assert_eq!(
        (code(&o), err(&o).as_str()),
        (1, "low settings: app.editor is not set.\n")
    );
}

#[test]
fn local_writes_this_projects_own_file_and_never_the_shared_one() {
    let home = Home::new("local");
    // Not a project yet.
    let o = home.low(&["set", "context.warn_pct", "50", "--local"]);
    assert_eq!(
        (code(&o), err(&o).as_str()),
        (1, "low settings: This folder is not a project.\n")
    );

    std::fs::create_dir_all(home.work().join(".low")).unwrap();
    let o = home.low(&["set", "context.warn_pct", "50", "--local"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(
        out(&o).contains("LOW reads this project's files once you trust it"),
        "{}",
        out(&o)
    );
    let local = home.work().join(".low/settings.local.toml");
    assert!(read(&local).contains("warn_pct = 50"));
    // Not trusted: config.toml's value (the default) is still the one in effect.
    assert_eq!(out(&home.low(&["get", "context.warn_pct"])), "70\n");

    // A key a project may not hold.
    let o = home.low(&["set", "ui.mouse", "false", "--local"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).starts_with("low settings: `ui.mouse` belongs in config.toml: "),
        "{}",
        err(&o)
    );

    // The shared file: refused, and not made.
    for args in [
        &["set", "context.warn_pct", "40", "--project"][..],
        &["unset", "context.warn_pct", "--project"][..],
    ] {
        let o = home.low(args);
        assert_eq!(
            (code(&o), err(&o).as_str()),
            (
                1,
                "low settings: LOW does not write a project's shared .low/settings.toml; edit it by hand.\n"
            )
        );
    }
    assert!(!home.work().join(".low/settings.toml").exists());

    let o = home.low(&["unset", "context.warn_pct", "--local"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(!read(&local).contains("warn_pct"));
}

#[test]
fn the_shell_rewind_bell_and_allowlist_keys_can_be_set() {
    // plan-windows-shell: every key Settings shows for it, though config.toml leaves them
    // out while they are the default.
    let home = Home::new("shell");
    for (key, value, written, applies) in [
        (
            "shell.windows",
            "pwsh",
            "windows = \"pwsh\"",
            "from a session's next context",
        ),
        (
            "shell.path",
            "C:/Git/bin/bash.exe",
            "path = \"C:/Git/bin/bash.exe\"",
            "from a session's next context",
        ),
        ("shell.timeout_secs", "300", "timeout_secs = 300", "now"),
        (
            "shell.max_timeout_secs",
            "1200",
            "max_timeout_secs = 1200",
            "now",
        ),
        ("shell.background_max", "4", "background_max = 4", "now"),
        (
            "rewind.commands",
            "false",
            "commands = false",
            "to sessions opened afterwards",
        ),
        ("rewind.max_files", "5000", "max_files = 5000", ""),
        ("ui.bell", "notify", "bell = \"notify\"", "now"),
        (
            "sandbox.network",
            "allowlist",
            "network = \"allowlist\"",
            "to sessions opened afterwards",
        ),
        (
            "sandbox.allow_sets",
            "[\"rust\", \"npm\"]",
            "allow_sets = [\"rust\", \"npm\"]",
            "to sessions opened afterwards",
        ),
        (
            "sandbox.allow_domains",
            "[\"internal.example.com\"]",
            "allow_domains = [\"internal.example.com\"]",
            "to sessions opened afterwards",
        ),
    ] {
        let o = home.low(&["set", key, value]);
        assert_eq!(code(&o), 0, "{key}: {}", err(&o));
        if !applies.is_empty() {
            assert!(
                out(&o).contains(&format!("It applies {applies}.")),
                "{key}: {}",
                out(&o)
            );
        }
        assert!(
            read(&home.config()).contains(written),
            "{key}: {}",
            read(&home.config())
        );
        let o = home.low(&["get", key]);
        assert_eq!(code(&o), 0, "{key}: {}", err(&o));
    }
    assert_eq!(out(&home.low(&["get", "shell.windows"])), "pwsh\n");
    assert_eq!(out(&home.low(&["get", "sandbox.network"])), "allowlist\n");
    assert_eq!(
        out(&home.low(&["get", "sandbox.allow_sets"])),
        "[\"rust\",\"npm\"]\n"
    );

    // The schema still decides: a shell LOW does not know is refused, and nothing written.
    let before = read(&home.config());
    let o = home.low(&["set", "shell.windows", "fish"]);
    assert_eq!(code(&o), 1, "{}", out(&o));
    assert_eq!(read(&home.config()), before);

    let o = home.low(&["unset", "shell.windows"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(!read(&home.config()).contains("windows ="));
}
