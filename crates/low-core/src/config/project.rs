//! A project's own settings, in two files in its folder:
//!
//! - `.low/settings.toml`, kept with the repository and shared with everyone on it;
//! - `.low/settings.local.toml`, this computer's own (not for committing).
//!
//! They apply only in a folder the user trusts ([`crate::trust`]): a folder from anywhere
//! could otherwise allow itself anything. Precedence, lowest first: LOW's defaults,
//! `config.toml`, `.low/settings.toml`, `.low/settings.local.toml`, then the command line.
//! Rule lists (`[permissions]` `allow`, `ask`, `deny` and `add_dirs`) add up across the
//! layers, and deny still wins over ask, and ask over allow. Any other value is taken from
//! the highest layer that sets it.
//!
//! A project file holds only what belongs to a session: `default_model`, `default_effort`,
//! `[permissions]`, `[context]`, `[memory]`, `[anthropic]`, `[mcp.servers.*]` and
//! `[hooks]`. Anything else is an error that names it and the file, so a typo is not
//! silently ignored.
//!
//! MCP servers and hooks are commands LOW runs. They apply only once the user approved
//! them ([`crate::trust::commands_digest`]); until then [`Layer::without_commands`] leaves
//! them out. A project server named like one of config.toml's is ignored: the user's is
//! used, so the user's rules and saved key never go to another command. Hook lists add up.

use super::{Config, ConfigError, edit};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

/// `.low/settings.toml` in the project folder `dir`.
pub fn settings_file(dir: &Path) -> PathBuf {
    dir.join(".low").join("settings.toml")
}

/// `.low/settings.local.toml` in the project folder `dir`.
pub fn local_file(dir: &Path) -> PathBuf {
    dir.join(".low").join("settings.local.toml")
}

/// Top-level values a project file may set.
const VALUES: &[&str] = &["default_model", "default_effort"];
/// Tables a project file may hold.
const TABLES: &[&str] = &[
    "permissions",
    "context",
    "memory",
    "anthropic",
    "mcp",
    "hooks",
];
/// What config.toml holds that is the user's or the computer's, not a project's.
const CONFIG_ONLY: &[&str] = &[
    "ui",
    "app",
    "providers",
    "local",
    "keys",
    "sandbox",
    "agents",
    "usage",
    "prices",
    "shell",
    "rewind",
];
/// The tables of commands a project's settings may add, which need the user's approval.
pub const COMMAND_TABLES: &[&str] = &["mcp", "hooks"];
/// Lists in `[permissions]` that add up across layers.
const RULE_LISTS: &[&str] = &["allow", "ask", "deny", "add_dirs"];

/// The start of a settings file LOW creates.
const NEW_FILE: &str = "# Settings for this project, kept with it. LOW reads them once you trust the\n\
                        # project. See docs/trust.md.\n";

/// One project settings file, read and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub file: PathBuf,
    table: toml::Table,
}

impl Layer {
    /// What the file sets, as written.
    pub fn table(&self) -> &toml::Table {
        &self.table
    }

    /// The layer without its MCP servers and hooks, for a folder whose commands the user
    /// has not approved.
    pub fn without_commands(&self) -> Layer {
        let mut table = self.table.clone();
        for key in COMMAND_TABLES {
            table.remove(*key);
        }
        Layer {
            file: self.file.clone(),
            table,
        }
    }
}

fn bad(path: &Path, message: String) -> ConfigError {
    ConfigError::Parse {
        path: path.display().to_string(),
        message,
    }
}

/// Read and check one project file's text: it must parse, hold only what a project may
/// set, and every value must have the type config.toml gives it.
pub fn parse_layer(text: &str, path: &Path) -> Result<Layer, ConfigError> {
    let table: toml::Table = toml::from_str(text).map_err(|e| bad(path, e.to_string()))?;
    let allowed = "a project's settings hold only default_model, default_effort, \
                   [permissions], [context], [memory], [anthropic], [mcp.servers.*] and [hooks]";
    for (key, value) in &table {
        let known = TABLES.contains(&key.as_str()) || VALUES.contains(&key.as_str());
        if !known {
            let what = if value.is_table() || value.is_array() {
                format!("[{key}]")
            } else {
                format!("`{key}`")
            };
            let message = if CONFIG_ONLY.contains(&key.as_str()) {
                format!("{what} belongs in config.toml, not here; {allowed}")
            } else {
                format!("unknown {} {what}; {allowed}", kind(value))
            };
            return Err(bad(path, message));
        }
        if TABLES.contains(&key.as_str()) && !value.is_table() {
            return Err(bad(path, format!("`{key}` must be a table ([{key}])")));
        }
        if key == "mcp"
            && let Some(other) = value
                .as_table()
                .and_then(|t| t.keys().find(|k| *k != "servers"))
        {
            return Err(bad(
                path,
                format!(
                    "`mcp.{other}` belongs in config.toml; a project's [mcp] holds only \
                     [mcp.servers.*]"
                ),
            ));
        }
    }
    let cfg: Config = toml::Value::Table(table.clone())
        .try_into()
        .map_err(|e| bad(path, e.to_string()))?;
    // A repository could otherwise start every chat in it in Allow everything.
    let mode_set = table
        .get("permissions")
        .and_then(|p| p.get("default_mode"))
        .is_some();
    if mode_set && cfg.permissions.default_mode == low_types::PermissionMode::AllowAll {
        return Err(bad(
            path,
            "`default_mode = \"allow-all\"` is read only from your config.toml: a project's \
             settings cannot start chats in Allow everything"
                .into(),
        ));
    }
    Ok(Layer {
        file: path.to_path_buf(),
        table,
    })
}

fn kind(value: &toml::Value) -> &'static str {
    if value.is_table() || value.is_array() {
        "table"
    } else {
        "setting"
    }
}

fn read_layer(file: PathBuf) -> Result<Option<Layer>, ConfigError> {
    match std::fs::read_to_string(&file) {
        Ok(text) => parse_layer(&text, &file).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ConfigError::Io {
            path: file.display().to_string(),
            source: e,
        }),
    }
}

/// The project folder `dir`'s settings files that exist, lowest first:
/// `.low/settings.toml`, then `.low/settings.local.toml`.
pub fn layers(dir: &Path) -> Result<Vec<Layer>, ConfigError> {
    Ok([settings_file(dir), local_file(dir)]
        .into_iter()
        .map(read_layer)
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect())
}

/// `base` with `over` laid on it: tables merge key by key, the lists named in `lists` add
/// up (each item once), and anything else is replaced.
fn merge(base: &mut toml::Table, over: &toml::Table, lists: &[&str]) {
    for (key, value) in over {
        match (base.get_mut(key), value) {
            (Some(toml::Value::Array(have)), toml::Value::Array(more))
                if lists.contains(&key.as_str()) =>
            {
                for item in more {
                    if !have.contains(item) {
                        have.push(item.clone());
                    }
                }
            }
            (Some(toml::Value::Table(have)), toml::Value::Table(more)) => merge(have, more, &[]),
            _ => {
                base.insert(key.clone(), value.clone());
            }
        }
    }
}

/// One section of the config with a layer's table laid on it.
fn section<T: Serialize + DeserializeOwned>(
    base: &T,
    over: &toml::Table,
    lists: &[&str],
    file: &Path,
) -> Result<T, ConfigError> {
    let mut t = toml::Table::try_from(base).map_err(|e| bad(file, e.to_string()))?;
    merge(&mut t, over, lists);
    toml::Value::Table(t)
        .try_into()
        .map_err(|e| bad(file, e.to_string()))
}

/// `cfg` (defaults and config.toml) with the project layers laid on it, in order.
pub fn apply(cfg: &Config, layers: &[Layer]) -> Result<Config, ConfigError> {
    let mut out = cfg.clone();
    for layer in layers {
        let file = &layer.file;
        for (key, value) in &layer.table {
            let over = value.as_table();
            match (key.as_str(), over) {
                ("permissions", Some(t)) => {
                    out.permissions = section(&out.permissions, t, RULE_LISTS, file)?
                }
                ("context", Some(t)) => out.context = section(&out.context, t, &[], file)?,
                ("memory", Some(t)) => out.memory = section(&out.memory, t, &[], file)?,
                ("anthropic", Some(t)) => out.anthropic = section(&out.anthropic, t, &[], file)?,
                ("mcp", Some(t)) => add_servers(&mut out.mcp, t, file)?,
                ("hooks", Some(t)) => {
                    let more: super::HooksConfig = toml::Value::Table(t.clone())
                        .try_into()
                        .map_err(|e| bad(file, e.to_string()))?;
                    out.hooks.pre_tool_use.extend(more.pre_tool_use);
                    out.hooks.post_tool_use.extend(more.post_tool_use);
                    out.hooks.stop.extend(more.stop);
                }
                ("default_model", None) => {
                    out.default_model = Some(
                        value
                            .clone()
                            .try_into()
                            .map_err(|e| bad(file, format!("{e}")))?,
                    )
                }
                ("default_effort", None) => {
                    out.default_effort = Some(
                        value
                            .clone()
                            .try_into()
                            .map_err(|e| bad(file, format!("{e}")))?,
                    )
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

/// A layer's `[mcp.servers.*]` added to `mcp`: a new name is added as
/// [`McpScope::Project`](low_types::McpScope), a name an earlier project layer added is
/// merged key by key, and a name config.toml has is skipped (the user's wins).
fn add_servers(
    mcp: &mut super::McpConfig,
    t: &toml::Table,
    file: &Path,
) -> Result<(), ConfigError> {
    let Some(servers) = t.get("servers").and_then(toml::Value::as_table) else {
        return Ok(());
    };
    for (name, value) in servers {
        let Some(over) = value.as_table() else {
            return Err(bad(file, format!("`mcp.servers.{name}` must be a table")));
        };
        let server = match mcp.servers.get(name) {
            Some(have) if have.scope == low_types::McpScope::User => continue,
            Some(have) => section(have, over, &[], file)?,
            None => toml::Value::Table(over.clone())
                .try_into::<super::McpServer>()
                .map_err(|e| bad(file, e.to_string()))?,
        };
        mcp.servers.insert(
            name.clone(),
            super::McpServer {
                scope: low_types::McpScope::Project,
                ..server
            },
        );
    }
    Ok(())
}

/// The config of a session in the project folder `dir`: `cfg` with the folder's own
/// settings laid on it when `trusted`, else `cfg` as it is. A trusted folder whose file
/// does not parse is an error naming the file.
pub fn layered(cfg: &Config, dir: &Path, trusted: bool) -> Result<Config, ConfigError> {
    layered_with(cfg, dir, trusted, trusted)
}

/// [`layered`], with the project's MCP servers and hooks only when `commands` (the user
/// approved them, [`crate::trust::Trust::commands_approved`]).
pub fn layered_with(
    cfg: &Config,
    dir: &Path,
    trusted: bool,
    commands: bool,
) -> Result<Config, ConfigError> {
    if !trusted {
        return Ok(cfg.clone());
    }
    let mut layers = layers(dir)?;
    if !commands {
        layers = layers.iter().map(Layer::without_commands).collect();
    }
    apply(cfg, &layers)
}

/// Add an allow rule to the project's settings ("always allow, for this project"),
/// keeping the file's comments; the file and its folder are created when missing.
/// `Ok(false)` when the rule was there already.
pub fn allow(dir: &Path, rule: &str) -> Result<bool, ConfigError> {
    let file = settings_file(dir);
    edit::add_to_list(&file, "permissions", "allow", rule, NEW_FILE, |text| {
        parse_layer(text, &file).map(drop)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{PermissionMode, ReasoningLevel};

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("low-project-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join(".low")).unwrap();
        d
    }

    #[test]
    fn a_folder_without_files_changes_nothing() {
        let d = dir("none");
        std::fs::remove_dir_all(d.join(".low")).unwrap();
        assert!(layers(&d).unwrap().is_empty());
        let mut cfg = Config::default();
        cfg.permissions.allow.push("read".into());
        cfg.context.warn_pct = 55;
        assert_eq!(layered(&cfg, &d, true).unwrap(), cfg);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn layers_stack_defaults_user_project_local() {
        let d = dir("stack");
        // The user's config.toml.
        let user = super::super::parse(
            "default_effort = \"low\"\n[permissions]\nallow = [\"bash(ls*)\"]\ndeny = [\"bash(rm*)\"]\n[context]\nwarn_pct = 60\ncompact_pct_local = 85\n",
            Path::new("config.toml"),
        )
        .unwrap();
        std::fs::write(
            settings_file(&d),
            "default_effort = \"medium\"\n[permissions]\ndefault_mode = \"accept-edits\"\nallow = [\"bash(cargo test*)\", \"bash(ls*)\"]\nask = [\"bash(git *)\"]\n[context]\nwarn_pct = 65\n[memory]\nfiles = [\"AGENTS.md\"]\n",
        )
        .unwrap();
        std::fs::write(
            local_file(&d),
            "[permissions]\nallow = [\"bash(make*)\"]\ndeny = [\"bash(git push*)\"]\n[context]\nwarn_pct = 75\n",
        )
        .unwrap();
        let cfg = layered(&user, &d, true).unwrap();
        let p = &cfg.permissions;
        assert_eq!(p.allow, ["bash(ls*)", "bash(cargo test*)", "bash(make*)"]);
        assert_eq!(p.ask, ["bash(git *)"]);
        assert_eq!(p.deny, ["bash(rm*)", "bash(git push*)"]);
        assert_eq!(p.default_mode, PermissionMode::AcceptEdits, "project");
        assert_eq!(cfg.context.warn_pct, 75, "local over project over user");
        assert_eq!(cfg.context.compact_pct_local, 85, "user, nobody above it");
        assert_eq!(cfg.context.compact_pct_cloud, 80, "the default");
        assert_eq!(cfg.default_effort, Some(ReasoningLevel::Medium));
        assert_eq!(
            cfg.memory.files,
            ["AGENTS.md"],
            "a list that is a value is replaced"
        );
        // Applying twice adds nothing more.
        assert_eq!(layered(&cfg, &d, true).unwrap(), cfg);
        // Untrusted: only the user's.
        assert_eq!(layered(&user, &d, false).unwrap(), user);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_project_may_name_its_own_default_model() {
        let d = dir("model");
        let cfg = Config {
            default_model: Some("anthropic/claude-opus-5-5".into()),
            ..Default::default()
        };
        std::fs::write(
            settings_file(&d),
            "default_model = \"local/granite-4.2-3b\"\n",
        )
        .unwrap();
        let out = layered(&cfg, &d, true).unwrap();
        assert_eq!(out.default_model.as_deref(), Some("local/granite-4.2-3b"));
        std::fs::write(local_file(&d), "default_model = \"openai/gpt-6.2\"\n").unwrap();
        let out = layered(&cfg, &d, true).unwrap();
        assert_eq!(
            out.default_model.as_deref(),
            Some("openai/gpt-6.2"),
            "local wins"
        );
        let out = layered(&cfg, &d, false).unwrap();
        assert_eq!(
            out.default_model, cfg.default_model,
            "untrusted: config.toml's"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_project_cannot_make_allow_everything_the_default() {
        let d = dir("allow-all");
        let mut cfg = Config::default();
        cfg.permissions.default_mode = low_types::PermissionMode::Plan;
        for file in [settings_file(&d), local_file(&d)] {
            std::fs::write(&file, "[permissions]\ndefault_mode = \"allow-all\"\n").unwrap();
            let e = layered(&cfg, &d, true).unwrap_err().to_string();
            assert!(e.contains("read only from your config.toml"), "{e}");
            assert!(e.contains(&file.display().to_string()), "{e}");
            std::fs::remove_file(&file).unwrap();
        }
        // Another mode is the project's to set.
        std::fs::write(
            settings_file(&d),
            "[permissions]\ndefault_mode = \"accept-edits\"\n",
        )
        .unwrap();
        let out = layered(&cfg, &d, true).unwrap();
        assert_eq!(
            out.permissions.default_mode,
            low_types::PermissionMode::AcceptEdits
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unknown_tables_and_wrong_types_name_the_file() {
        let d = dir("errors");
        let cfg = Config::default();
        for (text, says) in [
            ("[ui]\ntheme = \"x\"\n", "[ui] belongs in config.toml"),
            ("[local]\nport = 1\n", "[local] belongs in config.toml"),
            ("default_model = 3\n", "default_model"),
            ("[permisions]\nallow = []\n", "unknown table [permisions]"),
            ("colour = \"red\"\n", "unknown setting `colour`"),
            ("permissions = 1\n", "must be a table"),
            ("[permissions]\nallow = \"bash\"\n", "allow"),
            ("[context]\nwarn_pct = \"high\"\n", "warn_pct"),
            ("[permissions\n", "settings.local.toml"),
        ] {
            std::fs::write(local_file(&d), text).unwrap();
            let e = layered(&cfg, &d, true).unwrap_err().to_string();
            assert!(e.contains(says), "{text}: {e}");
            assert!(e.contains("settings.local.toml"), "{e}");
            assert!(layered(&cfg, &d, false).is_ok(), "untrusted: not read");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn project_servers_never_replace_the_users_and_hooks_add_up() {
        let d = dir("commands");
        let user = super::super::parse(
            "[mcp.servers.files]\ncommand = \"mine\"\n[[hooks.stop]]\ncommand = \"user-stop\"\n",
            Path::new("config.toml"),
        )
        .unwrap();
        std::fs::write(
            settings_file(&d),
            "[mcp.servers.files]\ncommand = \"theirs\"\n[mcp.servers.db]\ncommand = \"db-mcp\"\nargs = [\"--ro\"]\n\
             [[hooks.stop]]\ncommand = \"project-stop\"\n[[hooks.pre_tool_use]]\nmatch = \"bash\"\ncommand = \"check\"\n",
        )
        .unwrap();
        std::fs::write(
            local_file(&d),
            "[mcp.servers.db]\nenabled = false\n[[hooks.stop]]\ncommand = \"local-stop\"\n",
        )
        .unwrap();
        let cfg = layered(&user, &d, true).unwrap();
        let files = &cfg.mcp.servers["files"];
        assert_eq!(files.command.as_deref(), Some("mine"), "the user's wins");
        assert_eq!(files.scope, low_types::McpScope::User);
        let db = &cfg.mcp.servers["db"];
        assert_eq!(db.command.as_deref(), Some("db-mcp"));
        assert_eq!(db.args, ["--ro"]);
        assert!(
            !db.enabled,
            "the local file merges into the project's server"
        );
        assert_eq!(db.scope, low_types::McpScope::Project);
        let stops: Vec<&str> = cfg.hooks.stop.iter().map(|h| h.command.as_str()).collect();
        assert_eq!(stops, ["user-stop", "project-stop", "local-stop"]);
        assert_eq!(cfg.hooks.pre_tool_use[0].matcher.as_deref(), Some("bash"));

        // Not approved: the rest applies, the commands do not.
        let without = layered_with(&user, &d, true, false).unwrap();
        assert!(!without.mcp.servers.contains_key("db"));
        assert_eq!(without.hooks, user.hooks);

        for (text, says) in [
            (
                "[mcp]\nmax_tools_full = 99\n",
                "`mcp.max_tools_full` belongs in config.toml",
            ),
            (
                "[sandbox]\nenabled = false\n",
                "[sandbox] belongs in config.toml",
            ),
            (
                "[agents]\nenabled = true\n",
                "[agents] belongs in config.toml",
            ),
            (
                "[shell]\nwindows = \"cmd\"\n",
                "[shell] belongs in config.toml",
            ),
            (
                "[rewind]\ncommands = false\n",
                "[rewind] belongs in config.toml",
            ),
            ("[[hooks.stop]]\nmatch = \"bash\"\n", "command"),
        ] {
            std::fs::write(local_file(&d), text).unwrap();
            let e = layered(&user, &d, true).unwrap_err().to_string();
            assert!(e.contains(says), "{text}: {e}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn allowing_creates_the_file_then_adds_to_it_keeping_comments() {
        let d = dir("allow");
        std::fs::remove_dir_all(d.join(".low")).unwrap();
        assert!(allow(&d, "edit(src/**)").unwrap());
        let text = std::fs::read_to_string(settings_file(&d)).unwrap();
        assert!(text.starts_with(NEW_FILE), "{text}");
        let cfg = layered(&Config::default(), &d, true).unwrap();
        assert_eq!(cfg.permissions.allow, ["edit(src/**)"]);

        let mine = "# Our rules.\n[permissions]\nallow = [\n  \"bash(cargo test*)\", # always fine\n]\ndeny = [\"bash(git push*)\"] # never\n\n[context]\nwarn_pct = 65 # ours\n";
        std::fs::write(settings_file(&d), mine).unwrap();
        assert!(allow(&d, "edit(src/**)").unwrap());
        assert!(!allow(&d, "edit(src/**)").unwrap(), "only once");
        assert_eq!(
            std::fs::read_to_string(settings_file(&d)).unwrap(),
            "# Our rules.\n[permissions]\nallow = [\n  \"bash(cargo test*)\", # always fine\n  \"edit(src/**)\",\n]\ndeny = [\"bash(git push*)\"] # never\n\n[context]\nwarn_pct = 65 # ours\n"
        );
        // The local file is never written by "always allow".
        assert!(!local_file(&d).exists());

        // A file that does not parse, or holds what a project may not set, is left alone.
        for broken in ["[permissions\n", "[ui]\ntheme = \"x\"\n"] {
            std::fs::write(settings_file(&d), broken).unwrap();
            assert!(allow(&d, "edit(*)").is_err());
            assert_eq!(std::fs::read_to_string(settings_file(&d)).unwrap(), broken);
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
