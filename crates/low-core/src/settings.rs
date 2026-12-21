//! Settings as the apps change them: the bridge's `settings.*`, `keys.status` and
//! `rules.check` for the macOS app, and the egui app's Settings route, which runs in the
//! same process as the engine.
//!
//! - [`get`] reads config.toml as the engine does, defaults filled in, and says why when it
//!   does not parse.
//! - [`locate`] checks a dotted key against the schema; [`set`] writes one in place through
//!   [`config::edit`] (comments and layout kept, nothing written unless the result parses).
//! - [`key_status`] says where each provider's key comes from, never what it is.
//! - [`rule_check`] reads a permission rule as the engine would.

use crate::config::{self, Config, ConfigError, Paths, ProviderType, edit};
use crate::permissions::Rule;
use crate::secrets::{self, Keys};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// config.toml as the engine reads it, with defaults filled in, and why it does not parse
/// (the defaults are returned then).
pub fn get(paths: &Paths) -> (Config, Option<String>) {
    match config::load_user(paths) {
        Ok(c) => (c, None),
        Err(e) => (Config::default(), Some(e.to_string())),
    }
}

/// Where a dotted key lives in config.toml.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    /// The table (`permissions`, `app.notify`, `providers.lab`); `None` at the top level.
    pub table: Option<String>,
    pub key: String,
    /// The schema holds a float here, so a whole number is written as one (`15.0`).
    pub float: bool,
}

/// The fields of a `[providers.<id>]` table that take one value.
const PROVIDER_FIELDS: [&str; 7] = [
    "type",
    "base_url",
    "api_key_env",
    "hide",
    "body_encoding",
    "web_search",
    "parallel",
];

/// Check `key` against the schema: every key of the default configuration, a provider's
/// fields, its headers (`providers.lab.headers.x-team`), and an MCP server's `enabled`
/// (`mcp.servers.files.enabled`, Settings › MCP servers' toggle).
pub fn locate(key: &str) -> Result<Setting, String> {
    let parts: Vec<&str> = key.split('.').collect();
    let bare = |s: &&str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let unknown = || {
        format!("`{key}` is not a setting (the keys are those of config.toml, see docs/config.md)")
    };
    if !parts.iter().all(bare) {
        return Err(unknown());
    }
    let leaf = match parts.as_slice() {
        ["providers", _, "web_search"] => Value::Bool(false),
        // Sub-agents at once on this provider, 1 to 24 ([`check_value`]).
        ["providers", _, "parallel"] => Value::from(1),
        ["providers", _, field] if PROVIDER_FIELDS.contains(field) => Value::String(String::new()),
        ["providers", _, "headers", _] => Value::String(String::new()),
        ["providers", ..] => return Err(unknown()),
        ["mcp", "servers", _, "enabled"] => Value::Bool(true),
        // Tables left out of the serialised defaults while they are the default.
        ["profiles", "default"] => Value::String(String::new()),
        ["skills", "disabled"] => Value::Array(Vec::new()),
        ["tools", "web_search"] => Value::Bool(true),
        ["attachments", "image_detail" | "pdf"] => Value::String(String::new()),
        ["attachments", "strip_metadata"] => Value::Bool(true),
        ["attachments", "max_file_mb" | "keep_days"] => Value::from(0),
        // `[shell]`, `[rewind]`, `ui.bell` and the allowlist's lists (plan-windows-shell 2),
        // left out of the serialised defaults while they are the default.
        ["shell", "windows" | "path"] => Value::String(String::new()),
        [
            "shell",
            "timeout_secs" | "max_timeout_secs" | "background_max",
        ] => Value::from(0),
        ["rewind", "commands"] => Value::Bool(true),
        ["rewind", "max_files" | "max_file_mb" | "max_scan_ms"] => Value::from(0),
        ["ui", "bell"] => Value::String(String::new()),
        ["sandbox", "allow_sets" | "allow_domains"] => Value::Array(Vec::new()),
        ["sandbox", "always_ask_to_leave"] => Value::Bool(false),
        // Left out of the serialised defaults too (plan-tui-settings 1.3, finding 5).
        ["secrets", "store"] => Value::String(String::new()),
        ["usage", "record"] => Value::Bool(true),
        ["app", "editor"] => Value::String(String::new()),
        ["mcp", "servers", ..] => return Err(unknown()),
        _ => {
            let defaults = serde_json::to_value(Config::default()).expect("the config serialises");
            let mut at = &defaults;
            for p in &parts {
                at = at.get(p).ok_or_else(unknown)?;
            }
            at.clone()
        }
    };
    if let Value::Object(fields) = &leaf {
        let example = fields
            .keys()
            .next()
            .map_or(String::new(), |k| format!(", such as `{key}.{k}`"));
        return Err(format!("`{key}` is a table: set one of its keys{example}"));
    }
    let (last, table) = parts.split_last().expect("split gives one part at least");
    Ok(Setting {
        table: (!table.is_empty()).then(|| table.join(".")),
        key: last.to_string(),
        float: leaf.is_f64(),
    })
}

/// A JSON value as TOML: a string, a number, a boolean, or a list of them. With `float`, a
/// whole number becomes a float.
pub fn toml_value(v: &Value, float: bool) -> Option<toml::Value> {
    let scalar = |v: &Value| -> Option<toml::Value> {
        Some(match v {
            Value::String(s) => toml::Value::String(s.clone()),
            Value::Bool(b) => toml::Value::Boolean(*b),
            Value::Number(n) => match n.as_i64() {
                Some(i) if !float => toml::Value::Integer(i),
                _ => toml::Value::Float(n.as_f64()?),
            },
            _ => return None,
        })
    };
    match v {
        Value::Array(items) => items
            .iter()
            .map(scalar)
            .collect::<Option<Vec<_>>>()
            .map(toml::Value::Array),
        other => scalar(other),
    }
}

/// Write `value` where `at` says, in place.
pub fn write(paths: &Paths, at: &Setting, value: toml::Value) -> Result<(), ConfigError> {
    edit::set_value(paths, at.table.as_deref(), &at.key, value)
}

/// Why [`set`] wrote nothing.
#[derive(Debug, thiserror::Error)]
pub enum SetError {
    /// The key is not a setting, or names a table.
    #[error("{0}")]
    Key(String),
    /// The file could not be read or written, or would not parse afterwards.
    #[error(transparent)]
    Config(#[from] ConfigError),
}

/// Set one key of config.toml in place, keeping comments and layout. A whole number where
/// the schema has a float is written as one. The caller reloads the host's configuration.
pub fn set(paths: &Paths, key: &str, value: toml::Value) -> Result<(), SetError> {
    let at = locate(key).map_err(SetError::Key)?;
    check_value(key, &value)?;
    let value = if at.float { floats(value) } else { value };
    write(paths, &at, value)?;
    Ok(())
}

/// Refuse a value the key cannot hold: `agents.parallel` and `providers.<id>.parallel` are
/// whole numbers from 1 to [`crate::subagent::PARALLEL_MAX`].
fn check_value(key: &str, value: &toml::Value) -> Result<(), SetError> {
    let max = i64::from(crate::subagent::PARALLEL_MAX);
    let parts = key.split('.').collect::<Vec<_>>();
    let what = match parts.as_slice() {
        ["agents", "parallel"] => "on a cloud model",
        ["providers", _, "parallel"] => "on this provider",
        _ => return Ok(()),
    };
    match value {
        toml::Value::Integer(n) if (1..=max).contains(n) => Ok(()),
        _ => Err(SetError::Key(format!(
            "`{key}` is how many sub-agents run at once {what}: a whole number from 1 to {max}"
        ))),
    }
}

/// The settings of one `[[local.models]]` entry that the apps change, by key: its
/// context (`ctx`: tokens, or `"auto"`) and its KV cache (`kv`: `f16`, `q8_0`, `q4_0`, ...),
/// which the not-enough-memory remedies "Use a 32K context" and "Use a q8_0 KV cache" set.
/// On the wire, `settings.set` with `key` `local.models.ctx` or `local.models.kv` and the
/// entry's id as `model`.
pub const LOCAL_MODEL_KEYS: [&str; 2] = ["ctx", "kv"];

/// The key of [`LOCAL_MODEL_KEYS`] that a dotted key names: `ctx` for `local.models.ctx`.
pub fn local_model_key(key: &str) -> Option<&'static str> {
    let field = key.strip_prefix("local.models.")?;
    LOCAL_MODEL_KEYS.into_iter().find(|k| *k == field)
}

/// Set one of [`LOCAL_MODEL_KEYS`] in the `[[local.models]]` entry whose id is `model`, in
/// place, keeping comments and layout; `None` takes it out, so it has its default again
/// (`ctx` back to `auto`). `ctx` takes a whole number from 512 to 1,048,576 or `"auto"`;
/// `kv` a llama.cpp cache type, written in its usual spelling (`q8` as `q8_0`). The caller
/// reloads the host's configuration; a running server keeps its settings until it starts
/// again.
pub fn set_local_model(
    paths: &Paths,
    model: &str,
    key: &str,
    value: Option<toml::Value>,
) -> Result<(), SetError> {
    let bad = |what: &str| SetError::Key(format!("{key} of a local model {what}"));
    let value = match (key, value) {
        (_, None) => None,
        ("ctx", Some(toml::Value::Integer(n))) if (512..=1_048_576).contains(&n) => {
            Some(toml::Value::Integer(n))
        }
        ("ctx", Some(toml::Value::String(s))) if s == "auto" => Some(toml::Value::String(s)),
        ("ctx", Some(_)) => {
            return Err(bad(
                "is a number of tokens from 512 to 1048576, or \"auto\"",
            ));
        }
        ("kv", Some(toml::Value::String(s))) => match low_local::shape::KvType::parse(&s) {
            Some(kv) => Some(toml::Value::String(kv.as_str().to_string())),
            None => return Err(bad("is a cache type: f16, q8_0, q4_0, ...")),
        },
        ("kv", Some(_)) => return Err(bad("is a cache type: f16, q8_0, q4_0, ...")),
        _ => {
            return Err(SetError::Key(format!(
                "`{key}` is not a setting of a local model (they are {})",
                LOCAL_MODEL_KEYS.join(", ")
            )));
        }
    };
    let (cfg, _) = get(paths);
    if cfg.local_model(model).is_none() {
        return Err(SetError::Key(format!("there is no local model {model}")));
    }
    config::edit_local::set_model_field(paths, model, key, value.as_ref())?;
    Ok(())
}

/// Check `key` for [`unset`]: a key of the schema, a whole table of it (`context`), a
/// custom server's table (`providers.lab`) or one of its headers, or `keys`.
fn unset_target(key: &str) -> Result<(), String> {
    let parts: Vec<&str> = key.split('.').collect();
    let bare = |s: &&str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let tables_of_servers = matches!(
        parts.as_slice(),
        ["providers", _] | ["providers", _, "headers"]
    );
    if (tables_of_servers || parts == ["keys"]) && parts.iter().all(bare) {
        return Ok(());
    }
    match locate(key) {
        Ok(_) => Ok(()),
        // A table of the schema: every key of it goes back to its default.
        Err(e) if e.starts_with(&format!("`{key}` is a table")) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Take one key of config.toml out, or a whole table (a custom server's
/// `providers.work-proxy`), keeping comments and layout, so it has its default again. A
/// key that is not in the file is no error. The caller reloads the host's configuration.
pub fn unset(paths: &Paths, key: &str) -> Result<(), SetError> {
    unset_target(key).map_err(SetError::Key)?;
    edit::unset_key(paths, key)?;
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Scopes and layers (plan-tui-settings 2.7)
// ---------------------------------------------------------------------------------------

/// Which file a write goes to: the terminal's settings area's scope, the same type.
pub use low_view::app::settings::Scope;

/// The start of a project's `.low/settings.local.toml` that LOW makes.
const NEW_LOCAL_FILE: &str = "# This computer's own settings for this project, not for committing. LOW reads\n\
                              # them once you trust the project. See docs/trust.md.\n";

/// The file of `scope`: config.toml, or one of the project folder `project`'s files.
/// `None` for a project's scope outside a project.
pub fn file_of(paths: &Paths, scope: Scope, project: Option<&Path>) -> Option<PathBuf> {
    match scope {
        Scope::User => Some(paths.config_file()),
        Scope::Project => project.map(config::project::settings_file),
        Scope::ProjectLocal => project.map(config::project::local_file),
    }
}

/// Why a write to `scope` is refused before anything is read: LOW never writes a
/// project's shared `.low/settings.toml` (owner decision Q5), a project's file holds only
/// a session's settings, and a project's scope needs a project.
fn refused(scope: Scope, key: &str, project: Option<&Path>) -> Option<String> {
    match scope {
        Scope::User => None,
        Scope::Project => Some(
            "LOW does not write a project's shared .low/settings.toml; edit it by hand.".into(),
        ),
        Scope::ProjectLocal if project.is_none() => Some("This folder is not a project.".into()),
        Scope::ProjectLocal if !low_view::app::settings::project_may_set(key) => Some(format!(
            "`{key}` belongs in config.toml: {}",
            low_view::app::settings::PROJECT_HOLDS
        )),
        Scope::ProjectLocal => None,
    }
}

/// [`set`] in `scope`'s file. A project's own file of this computer (`.low/settings.local
/// .toml`) is made with its folder when missing, and checked as the engine reads it
/// (`config::project::parse_layer`), so a key a project may not hold is refused in the
/// engine's own words. The shared `.low/settings.toml` is never written.
pub fn set_in(
    paths: &Paths,
    scope: Scope,
    project: Option<&Path>,
    key: &str,
    value: toml::Value,
) -> Result<(), SetError> {
    if let Some(why) = refused(scope, key, project) {
        return Err(SetError::Key(why));
    }
    let at = locate(key).map_err(SetError::Key)?;
    check_value(key, &value)?;
    let value = if at.float { floats(value) } else { value };
    match scope {
        Scope::User => write(paths, &at, value)?,
        _ => {
            let file = file_of(paths, scope, project).expect("refused outside a project");
            let check = file.clone();
            edit::set_value_in(
                &file,
                at.table.as_deref(),
                &at.key,
                value,
                NEW_LOCAL_FILE,
                |text| config::project::parse_layer(text, &check).map(drop),
            )?;
        }
    }
    Ok(())
}

/// [`unset`] in `scope`'s file; a file or key that is not there is no error.
pub fn unset_in(
    paths: &Paths,
    scope: Scope,
    project: Option<&Path>,
    key: &str,
) -> Result<(), SetError> {
    if let Some(why) = refused(scope, key, project) {
        return Err(SetError::Key(why));
    }
    match scope {
        Scope::User => unset(paths, key),
        _ => {
            unset_target(key).map_err(SetError::Key)?;
            let file = file_of(paths, scope, project).expect("refused outside a project");
            let check = file.clone();
            edit::unset_key_in(&file, key, |text| {
                config::project::parse_layer(text, &check).map(drop)
            })?;
            Ok(())
        }
    }
}

/// A TOML table as JSON.
fn json_of(table: &toml::Table) -> Value {
    serde_json::to_value(table).unwrap_or(Value::Null)
}

/// Where each value comes from (plan-tui-settings 2.7): LOW's defaults, config.toml's own
/// keys, and the project folder `project`'s files that exist, each as written, with
/// whether LOW reads them (the folder is trusted) and why one does not parse. Command-line
/// flags are the caller's to add.
pub fn layers(paths: &Paths, project: Option<&Path>) -> low_view::app::settings::Layers {
    use low_view::app::settings::{Layer, Layers};
    let defaults = serde_json::to_value(Config::default()).unwrap_or(Value::Null);
    let user = std::fs::read_to_string(paths.config_file())
        .ok()
        .and_then(|t| toml::from_str::<toml::Table>(&t).ok())
        .map_or_else(|| Value::Object(Default::default()), |t| json_of(&t));
    let mut out = Layers {
        defaults,
        user,
        folder: project.map(|p| p.display().to_string()),
        ..Layers::default()
    };
    let Some(dir) = project else {
        return out;
    };
    let trusted = crate::trust::is_trusted(paths, dir);
    for (scope, file) in [
        (Scope::Project, config::project::settings_file(dir)),
        (Scope::ProjectLocal, config::project::local_file(dir)),
    ] {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let (values, error) = match config::project::parse_layer(&text, &file) {
            Ok(l) => (json_of(l.table()), None),
            Err(e) => (Value::Object(Default::default()), Some(e.to_string())),
        };
        out.project.push(Layer {
            scope,
            file: file.display().to_string(),
            values,
            trusted,
            error,
        });
    }
    out
}

/// The line (from 1) where `key` is in `file`, for the editor: a dotted key, a table
/// (`mcp.servers.files`), the nth hook from 0 (`hooks.pre_tool_use[1]`), or the header of
/// the table a key not set would go in. `None` when the file is missing or has neither.
pub fn line_of(file: &Path, key: &str) -> Option<u32> {
    let text = std::fs::read_to_string(file).ok()?;
    edit::line_in(&text, key)
}

/// Give an action of the keyboard map its chords in `[keys]` (one is written as a string,
/// several or none as a list), or take it out of `[keys]` (`None`), so it has its default
/// again. The caller checks the action and the chords, and reloads the configuration.
pub fn set_keys(paths: &Paths, action: &str, chords: Option<&[String]>) -> Result<(), SetError> {
    match chords {
        None => edit::unset_in_table(paths, "keys", action)?,
        Some([one]) => edit::set_value(
            paths,
            Some("keys"),
            action,
            toml::Value::String(one.clone()),
        )?,
        Some(many) => edit::set_value(
            paths,
            Some("keys"),
            action,
            toml::Value::Array(many.iter().cloned().map(toml::Value::String).collect()),
        )?,
    }
    Ok(())
}

fn floats(v: toml::Value) -> toml::Value {
    match v {
        toml::Value::Integer(i) => toml::Value::Float(i as f64),
        toml::Value::Array(items) => toml::Value::Array(items.into_iter().map(floats).collect()),
        other => other,
    }
}

// ---------------------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------------------

/// Built-in providers that take a key, in the order [`key_status`] lists them.
pub const KEYED: [&str; 4] = ["anthropic", "openai", "openrouter", "venice"];

/// Where a provider's key comes from. The key itself is never kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyOrigin {
    /// The environment variable named.
    Env(String),
    Keychain,
    /// `credentials.toml`.
    File,
    Missing,
}

/// A provider and where its key comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyState {
    pub provider: String,
    pub kind: ProviderType,
    pub origin: KeyOrigin,
}

/// Letters, digits, `-` and `_`: a provider id as config.toml and the keychain file it.
pub fn check_provider(id: &str) -> Result<(), String> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{id}` is not a provider id (letters, digits, - and _)"
        ))
    }
}

/// Providers with a key in `credentials.toml`, by name.
fn saved_in_file(paths: &Paths) -> Vec<String> {
    let text = std::fs::read_to_string(paths.config.join("credentials.toml")).unwrap_or_default();
    let table: toml::Table = toml::from_str(&text).unwrap_or_default();
    let mut names: Vec<String> = table
        .iter()
        .filter(|(_, v)| {
            v.get("api_key")
                .and_then(toml::Value::as_str)
                .is_some_and(|k| !k.trim().is_empty())
        })
        .map(|(k, _)| k.clone())
        .collect();
    names.sort();
    names
}

/// Where each provider's key comes from: the built-in providers that take a key, then
/// those configured in `[providers]` (all but Ollama, which needs none), then any other
/// with a key in `credentials.toml`.
pub fn key_status(cfg: &Config, keys: &Keys) -> Vec<KeyState> {
    let mut providers: Vec<(String, ProviderType, Option<String>)> = Vec::new();
    for id in KEYED {
        let (kind, env) = match cfg.providers.get(id) {
            Some(pc) => (pc.kind, pc.api_key_env.clone()),
            None => (
                secrets::builtin_kind(id).expect("a built-in provider"),
                None,
            ),
        };
        providers.push((id.to_string(), kind, env));
    }
    for (id, pc) in &cfg.providers {
        // Ollama needs no key, and ChatGPT signs in instead ([`account_status`]).
        if !KEYED.contains(&id.as_str())
            && !matches!(pc.kind, ProviderType::Ollama | ProviderType::Chatgpt)
        {
            providers.push((id.clone(), pc.kind, pc.api_key_env.clone()));
        }
    }
    for id in saved_in_file(keys.paths()) {
        if !providers.iter().any(|(p, ..)| *p == id) {
            let kind = secrets::builtin_kind(&id).unwrap_or(ProviderType::OpenaiCompatible);
            providers.push((id, kind, None));
        }
    }
    providers
        .into_iter()
        .map(|(provider, kind, env)| {
            // The key itself is dropped here; only where it was found is kept.
            let origin = match keys.lookup(&provider, kind, env.as_deref()) {
                Some((_, secrets::KeySource::Env(var))) => KeyOrigin::Env(var),
                Some((_, secrets::KeySource::Keychain(_))) => KeyOrigin::Keychain,
                Some((_, secrets::KeySource::File)) => KeyOrigin::File,
                None => KeyOrigin::Missing,
            };
            KeyState {
                provider,
                kind,
                origin,
            }
        })
        .collect()
}

/// Who is signed in to each sign-in provider, and where its tokens are (`None` when they
/// are gone): the built-in `chatgpt` once it has a record, then every `[providers]` entry
/// of that type. Never a token.
pub fn account_status(
    cfg: &Config,
    keys: &Keys,
) -> Vec<(String, low_types::AccountInfo, Option<secrets::KeySource>)> {
    let store = crate::auth::record::AccountStore::new(keys.clone(), keys.paths());
    let mut out = Vec::new();
    if !cfg.providers.contains_key("chatgpt")
        && let Some((info, source)) = store.status("chatgpt")
    {
        out.push(("chatgpt".to_string(), info, source));
    }
    for (id, pc) in &cfg.providers {
        if pc.kind == ProviderType::Chatgpt {
            let (info, source) = store.status(id).unwrap_or_default();
            out.push((id.clone(), info, source));
        }
    }
    out
}

/// The models a ChatGPT plan slot refused web search for, as `refusals.toml` remembers
/// them (sorted): the Providers page says so on the plan's card instead of failing
/// silently. Empty when none did, or for this version of LOW none was remembered yet.
pub fn search_refused(paths: &Paths, provider: &str) -> Vec<String> {
    crate::refusals::FileRefusals::new(paths)
        .models_refusing(provider, low_providers::responses::FIELD_WEB_SEARCH)
}

/// The kind of a provider: as `[providers]` configures it, else the built-in one.
pub fn provider_kind(cfg: &Config, id: &str) -> ProviderType {
    cfg.providers
        .get(id)
        .map(|p| p.kind)
        .or_else(|| secrets::builtin_kind(id))
        .unwrap_or(ProviderType::OpenaiCompatible)
}

// ---------------------------------------------------------------------------------------
// Rules
// ---------------------------------------------------------------------------------------

/// What [`Rule::parse`] makes of a rule, with the reason when it refuses it. A rule that
/// parses but names no tool would never match anything, so it fails too.
pub fn rule_check(rule: &str) -> Result<(), String> {
    let s = rule.trim();
    let example = "a rule looks like `bash(cargo test*)`, `edit(src/**)` or `read`";
    match Rule::parse(s) {
        None if s.is_empty() => Err(format!("the rule is empty; {example}")),
        // The parser refuses only an opening `(` without a `)` at the end.
        None => Err(format!("missing `)` at the end of `{s}`")),
        Some(r) if r.tool.is_empty() => Err(format!("`{s}` names no tool; {example}")),
        Some(r) if r.tool.contains(char::is_whitespace) => {
            Err(format!("`{}` is not a tool name; {example}", r.tool))
        }
        Some(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryKeyStore;
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::Arc;

    #[test]
    fn sign_ins_are_accounts_and_never_keys() {
        use crate::auth::record::{AccountRecord, AccountStore};
        use low_types::SignInState;
        let (home, paths) = temp_paths("accounts");
        let keys =
            Keys::with_store(&paths, Some(Arc::new(MemoryKeyStore::new()))).with_env(|_| None);
        let mut cfg = Config::default();
        assert!(
            account_status(&cfg, &keys).is_empty(),
            "nobody signed in: no row"
        );
        let store = AccountStore::new(keys.clone(), &paths);
        let record = AccountRecord {
            client_id: "oaiapp_1".into(),
            subject: Some("user-1".into()),
            email: Some("ada@example.com".into()),
            scopes: vec![crate::auth::oauth::PLAN_SCOPE.into()],
            access_token: Some("at-secret".into()),
            refresh_token: Some("rt-secret".into()),
            expires_at: crate::project::now_secs() + 3600,
            ..AccountRecord::default()
        };
        store.save("chatgpt", &record).unwrap();
        let rows = account_status(&cfg, &keys);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "chatgpt");
        assert_eq!(rows[0].1.state, SignInState::SignedIn);
        assert!(matches!(rows[0].2, Some(secrets::KeySource::Keychain(_))));
        // A second slot is listed even before it signs in; neither is an API key.
        cfg.providers.insert(
            "chatgpt-work".into(),
            toml::from_str("type = \"chatgpt\"").unwrap(),
        );
        let rows = account_status(&cfg, &keys);
        assert_eq!(rows[1].0, "chatgpt-work");
        assert_eq!(
            (rows[1].1.state, rows[1].2.clone()),
            (SignInState::None, None)
        );
        let listed: Vec<String> = key_status(&cfg, &keys)
            .into_iter()
            .map(|k| k.provider)
            .collect();
        assert!(
            !listed.iter().any(|p| p.starts_with("chatgpt")),
            "{listed:?}"
        );
        assert!(!format!("{rows:?}").contains("secret"));
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_local_model_s_context_and_cache_are_set_for_the_memory_remedies() {
        let (home, paths) = temp_paths("local-model");
        std::fs::create_dir_all(&paths.config).unwrap();
        let file = paths.config_file();
        std::fs::write(
            &file,
            "# mine\n[[local.models]]\nid = \"bonsai\" # big\npath = \"/m/bonsai.gguf\"\n",
        )
        .unwrap();
        assert_eq!(local_model_key("local.models.ctx"), Some("ctx"));
        assert_eq!(local_model_key("local.models.kv"), Some("kv"));
        assert_eq!(local_model_key("local.models.path"), None);
        set_local_model(&paths, "bonsai", "ctx", Some(toml::Value::Integer(32_768))).unwrap();
        // `q8` is written in its usual spelling.
        set_local_model(
            &paths,
            "bonsai",
            "kv",
            Some(toml::Value::String("q8".into())),
        )
        .unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("# mine\n"), "{text}");
        assert!(text.contains("id = \"bonsai\" # big\n"), "{text}");
        let m = get(&paths).0.local_model("bonsai").cloned().unwrap();
        assert_eq!(
            (m.ctx.fixed(), m.kv.as_deref()),
            (Some(32_768), Some("q8_0"))
        );
        // Back to the defaults.
        set_local_model(&paths, "bonsai", "ctx", None).unwrap();
        set_local_model(&paths, "bonsai", "kv", None).unwrap();
        let m = get(&paths).0.local_model("bonsai").cloned().unwrap();
        assert_eq!((m.ctx.fixed(), m.kv), (None, None));
        // What is refused writes nothing.
        let before = std::fs::read_to_string(&file).unwrap();
        for (model, key, value) in [
            ("bonsai", "ctx", toml::Value::Integer(100)),
            ("bonsai", "ctx", toml::Value::String("big".into())),
            ("bonsai", "kv", toml::Value::String("q9".into())),
            ("bonsai", "path", toml::Value::String("/x".into())),
            ("granite", "ctx", toml::Value::Integer(8192)),
        ] {
            let e = set_local_model(&paths, model, key, Some(value)).unwrap_err();
            assert!(matches!(e, SetError::Key(_)), "{e}");
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        set_local_model(
            &paths,
            "bonsai",
            "ctx",
            Some(toml::Value::String("auto".into())),
        )
        .unwrap();
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("ctx = \"auto\"\n")
        );
        let _ = std::fs::remove_dir_all(home);
    }

    fn temp_paths(tag: &str) -> (PathBuf, Paths) {
        let home = std::env::temp_dir().join(format!("low-settings-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        (home, paths)
    }

    #[test]
    fn the_three_keys_left_out_of_the_defaults_can_be_set() {
        for key in ["secrets.store", "usage.record", "app.editor"] {
            assert!(locate(key).is_ok(), "{key}");
        }
        let (_home, paths) = temp_paths("three-keys");
        set(&paths, "secrets.store", toml::Value::String("file".into())).unwrap();
        set(&paths, "usage.record", toml::Value::Boolean(false)).unwrap();
        set(
            &paths,
            "app.editor",
            toml::Value::String("code -g {path}:{line}".into()),
        )
        .unwrap();
        let (cfg, error) = get(&paths);
        assert_eq!(error, None);
        assert_eq!(cfg.secrets.store, config::SecretStore::File);
        assert!(!cfg.usage.record);
        assert_eq!(cfg.app.editor.as_deref(), Some("code -g {path}:{line}"));
    }

    #[test]
    fn a_project_may_set_what_the_engine_reads_from_a_project() {
        // low_view's project_may_set says what config::project::parse_layer accepts, for
        // every key the settings area can show.
        let dir = std::env::temp_dir().join(format!("low-may-set-{}", std::process::id()));
        let file = dir.join("settings.toml");
        let rows = low_view::app::settings::ROWS
            .iter()
            .chain(low_view::app::terminal::ROWS_TERMINAL);
        for key in rows.filter_map(|r| r.key()) {
            let Ok(at) = locate(key) else { continue };
            let defaults = serde_json::to_value(Config::default()).unwrap();
            let value = key
                .split('.')
                .try_fold(&defaults, |v, p| v.get(p))
                .and_then(|v| toml_value(v, at.float))
                .unwrap_or_else(|| {
                    // A default of none: a value the key takes.
                    let sample = if key == "default_effort" {
                        "high"
                    } else {
                        "local/x"
                    };
                    toml::Value::String(sample.into())
                });
            let mut doc = toml::Table::new();
            let mut t = &mut doc;
            for part in at.table.iter().flat_map(|t| t.split('.')) {
                t = t
                    .entry(part)
                    .or_insert_with(|| toml::Value::Table(Default::default()))
                    .as_table_mut()
                    .unwrap();
            }
            t.insert(at.key.clone(), value);
            let text = toml::to_string(&doc).unwrap();
            let accepted = config::project::parse_layer(&text, &file).is_ok();
            assert_eq!(
                low_view::app::settings::project_may_set(key),
                accepted,
                "{key}: {text}"
            );
        }
    }

    #[test]
    fn a_change_for_this_project_and_you_goes_to_its_own_file() {
        let (home, paths) = temp_paths("scope");
        let project = home.join("api");
        std::fs::create_dir_all(&project).unwrap();
        let p = Some(project.as_path());
        // Your settings: config.toml.
        set_in(
            &paths,
            Scope::User,
            p,
            "context.warn_pct",
            toml::Value::Integer(60),
        )
        .unwrap();
        assert_eq!(get(&paths).0.context.warn_pct, 60);
        // This project, only you: the file and its folder are made.
        set_in(
            &paths,
            Scope::ProjectLocal,
            p,
            "context.warn_pct",
            toml::Value::Integer(50),
        )
        .unwrap();
        let local = config::project::local_file(&project);
        let text = std::fs::read_to_string(&local).unwrap();
        assert!(text.starts_with("# This computer's own settings"), "{text}");
        assert!(text.contains("[context]\nwarn_pct = 50"), "{text}");
        // A key a project cannot hold, the shared file, and no project are refused, and
        // nothing is written.
        for (scope, key, project) in [
            (Scope::ProjectLocal, "app.density", p),
            (Scope::Project, "context.warn_pct", p),
            (Scope::ProjectLocal, "context.warn_pct", None),
        ] {
            let e = set_in(&paths, scope, project, key, toml::Value::Integer(1));
            assert!(matches!(e, Err(SetError::Key(_))), "{scope:?} {key}");
        }
        assert!(!config::project::settings_file(&project).exists());
        // The layers say where each value comes from.
        let l = layers(&paths, p);
        assert_eq!(l.folder.as_deref(), Some(project.to_str().unwrap()));
        assert_eq!(l.user["context"]["warn_pct"], json!(60));
        assert_eq!(l.project.len(), 1);
        assert_eq!(l.project[0].scope, Scope::ProjectLocal);
        assert_eq!(l.project[0].values["context"]["warn_pct"], json!(50));
        assert!(!l.project[0].trusted);
        assert_eq!(l.defaults["context"]["warn_pct"], json!(70));
        // Where the editor opens.
        assert_eq!(line_of(&local, "context.warn_pct"), Some(4));
        assert_eq!(line_of(&local, "context"), Some(3));
        assert_eq!(line_of(&local, "context.auto_compact"), Some(3));
        assert_eq!(line_of(&local, "memory.files"), None);
        // Back to the layer below.
        unset_in(&paths, Scope::ProjectLocal, p, "context.warn_pct").unwrap();
        let l = layers(&paths, p);
        assert_eq!(l.project[0].values["context"].get("warn_pct"), None);
    }

    #[test]
    fn settings_are_dotted_paths_the_schema_knows() {
        let s = |key: &str| locate(key).map(|s| (s.table, s.key, s.float));
        assert_eq!(
            s("default_model"),
            Ok((None, "default_model".into(), false))
        );
        assert_eq!(
            s("app.notify.sound"),
            Ok((Some("app.notify".into()), "sound".into(), false))
        );
        assert_eq!(
            s("context.max_read_secs_per_result"),
            Ok((
                Some("context".into()),
                "max_read_secs_per_result".into(),
                true
            ))
        );
        assert_eq!(
            s("permissions.default_mode"),
            Ok((Some("permissions".into()), "default_mode".into(), false))
        );
        assert_eq!(
            s("providers.work-proxy.base_url"),
            Ok((
                Some("providers.work-proxy".into()),
                "base_url".into(),
                false
            ))
        );
        assert_eq!(
            s("providers.lab.headers.x-team"),
            Ok((Some("providers.lab.headers".into()), "x-team".into(), false))
        );
        assert_eq!(
            s("mcp.servers.files.enabled"),
            Ok((Some("mcp.servers.files".into()), "enabled".into(), false))
        );
        assert_eq!(
            s("sandbox.network"),
            Ok((Some("sandbox".into()), "network".into(), false))
        );
        for key in [
            "image_detail",
            "pdf",
            "strip_metadata",
            "max_file_mb",
            "keep_days",
        ] {
            assert_eq!(
                s(&format!("attachments.{key}")),
                Ok((Some("attachments".into()), key.into(), false))
            );
        }
        for bad in [
            "mcp.servers.files.command",
            "mcp.servers.files",
            "",
            "ui.",
            "context.frobnicate",
            "providers.lab.api_key",
            "providers.lab",
            "ui.theme.dark",
            "default model",
            "local.models.0.id",
            "keys",
            "attachments.frobnicate",
        ] {
            assert!(locate(bad).is_err(), "{bad}");
        }
        let e = locate("context").unwrap_err();
        assert!(e.contains("is a table") && e.contains("context."), "{e}");
    }

    #[test]
    fn set_writes_in_place_keeping_comments() {
        let (home, paths) = temp_paths("set");
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(
            paths.config_file(),
            "# mine\n[context]\nwarn_pct = 70 # keep\n",
        )
        .unwrap();
        set(&paths, "context.warn_pct", toml::Value::Integer(65)).unwrap();
        set(
            &paths,
            "context.max_read_secs_per_result",
            toml::Value::Integer(20),
        )
        .unwrap();
        let text = std::fs::read_to_string(paths.config_file()).unwrap();
        assert!(text.contains("# mine") && text.contains("# keep"), "{text}");
        let (cfg, error) = get(&paths);
        assert_eq!(error, None);
        assert_eq!(cfg.context.warn_pct, 65);
        assert_eq!(cfg.context.max_read_secs_per_result, 20.0);
        assert!(matches!(
            set(&paths, "context.nope", toml::Value::Integer(1)),
            Err(SetError::Key(_))
        ));
        let e = set(&paths, "app.density", toml::Value::String("dense".into())).unwrap_err();
        assert!(
            matches!(e, SetError::Config(ConfigError::Parse { .. })),
            "{e}"
        );
        assert_eq!(get(&paths).0.app.density, config::Density::Comfortable);
        std::fs::write(paths.config_file(), "[app\n").unwrap();
        assert!(get(&paths).1.is_some());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_providers_sub_agents_at_once_is_a_number_from_one_to_twenty_four() {
        let (home, paths) = temp_paths("parallel");
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(
            paths.config_file(),
            "# mine\n[providers.together]\ntype = \"openai-compatible\"\nbase_url = \"https://api.together.xyz/v1\"\n",
        )
        .unwrap();
        assert_eq!(
            locate("providers.together.parallel").map(|s| (s.table, s.key, s.float)),
            Ok((Some("providers.together".into()), "parallel".into(), false))
        );
        set(
            &paths,
            "providers.together.parallel",
            toml::Value::Integer(4),
        )
        .unwrap();
        let text = std::fs::read_to_string(paths.config_file()).unwrap();
        assert!(
            text.contains("# mine") && text.contains("parallel = 4"),
            "{text}"
        );
        let (cfg, error) = get(&paths);
        assert_eq!(error, None);
        assert_eq!(cfg.providers["together"].parallel, Some(4));
        for key in ["providers.together.parallel", "agents.parallel"] {
            for bad in [
                toml::Value::Integer(0),
                toml::Value::Integer(25),
                toml::Value::String("4".into()),
                toml::Value::Float(2.5),
            ] {
                let e = set(&paths, key, bad.clone()).unwrap_err();
                assert!(
                    matches!(e, SetError::Key(ref w) if w.contains("1 to 24")),
                    "{key} {bad}: {e}"
                );
            }
        }
        assert_eq!(get(&paths).0.providers["together"].parallel, Some(4));
        set(
            &paths,
            "providers.together.parallel",
            toml::Value::Integer(24),
        )
        .unwrap();
        set(&paths, "agents.parallel", toml::Value::Integer(24)).unwrap();
        let (cfg, _) = get(&paths);
        assert_eq!(cfg.providers["together"].parallel, Some(24));
        assert_eq!(cfg.agents.parallel, 24);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn unset_and_keys_write_in_place_keeping_comments() {
        let (home, paths) = temp_paths("unset");
        std::fs::create_dir_all(&paths.config).unwrap();
        let mine = "# mine\ndefault_effort = \"high\" # hard\n\n[local]\nport = 8080 # fixed\n\
                    \n# the proxy\n[providers.work-proxy]\ntype = \"openai-compatible\"\n\
                    base_url = \"http://p/v1\"\n";
        std::fs::write(paths.config_file(), mine).unwrap();
        unset(&paths, "default_effort").unwrap();
        unset(&paths, "local.port").unwrap();
        unset(&paths, "providers.work-proxy").unwrap();
        // Not there: no error.
        unset(&paths, "providers.work-proxy").unwrap();
        let s = |c: &[&str]| c.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        set_keys(&paths, "app.palette", Some(&s(&["cmd+shift+p"]))).unwrap();
        set_keys(&paths, "turn.stop", Some(&[])).unwrap();
        set_keys(
            &paths,
            "session.switcher",
            Some(&s(&["ctrl+tab", "ctrl+`"])),
        )
        .unwrap();
        let text = std::fs::read_to_string(paths.config_file()).unwrap();
        assert_eq!(
            text,
            "# mine\n\n[local]\n\n# the proxy\n\n[keys]\n\"app.palette\" = \"cmd+shift+p\"\n\
             \"turn.stop\" = []\n\"session.switcher\" = [\"ctrl+tab\", \"ctrl+`\"]\n"
        );
        let cfg = get(&paths).0;
        assert_eq!(cfg.default_effort, None);
        assert_eq!(cfg.local.port, None);
        assert!(!cfg.providers.contains_key("work-proxy"));
        assert_eq!(cfg.keys["app.palette"].chords(), ["cmd+shift+p"]);
        // Back to the default: the entry goes.
        set_keys(&paths, "app.palette", None).unwrap();
        assert!(!get(&paths).0.keys.contains_key("app.palette"));
        for bad in ["ui.colour", "providers.a.b", "context.nope"] {
            assert!(matches!(unset(&paths, bad), Err(SetError::Key(_))), "{bad}");
        }
        assert_eq!(
            unset(&paths, "ui.colour").unwrap_err().to_string(),
            "`ui.colour` is not a setting (the keys are those of config.toml, see docs/config.md)"
        );
        // Whole tables of the schema, and `keys`, may go.
        unset(&paths, "keys").unwrap();
        unset(&paths, "context").unwrap();
        assert!(get(&paths).0.keys.is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn values_become_toml() {
        assert_eq!(
            toml_value(&json!(75), false),
            Some(toml::Value::Integer(75))
        );
        assert_eq!(toml_value(&json!(20), true), Some(toml::Value::Float(20.0)));
        assert_eq!(
            toml_value(&json!(12.5), false),
            Some(toml::Value::Float(12.5))
        );
        assert_eq!(
            toml_value(&json!(["read", true]), false),
            Some(toml::Value::Array(vec![
                toml::Value::String("read".into()),
                toml::Value::Boolean(true)
            ]))
        );
        for bad in [json!(null), json!({"a": 1}), json!([[1]]), json!([null])] {
            assert_eq!(toml_value(&bad, false), None, "{bad}");
        }
        assert_eq!(
            floats(toml::Value::Array(vec![toml::Value::Integer(1)])),
            toml::Value::Array(vec![toml::Value::Float(1.0)])
        );
    }

    #[test]
    fn key_status_names_where_a_key_comes_from_never_the_key() {
        let (home, paths) = temp_paths("keys");
        let store = Arc::new(MemoryKeyStore::new());
        let keys = Keys::with_store(&paths, Some(store.clone())).with_env(|k| match k {
            "OPENROUTER_API_KEY" => Some("sk-or-secret".into()),
            "VENICE_API_KEY" => Some("venice-secret".into()),
            _ => None,
        });
        keys.save("anthropic", "sk-ant-secret").unwrap();
        let cfg: Config = toml::from_str(
            "[providers.lab]\ntype = \"openai-compatible\"\nbase_url = \"http://x/v1\"\n\
             [providers.ollama]\ntype = \"ollama\"\n",
        )
        .unwrap();
        let status = key_status(&cfg, &keys);
        let origins: Vec<(&str, &KeyOrigin)> = status
            .iter()
            .map(|s| (s.provider.as_str(), &s.origin))
            .collect();
        assert_eq!(
            origins,
            [
                ("anthropic", &KeyOrigin::Keychain),
                ("openai", &KeyOrigin::Missing),
                ("openrouter", &KeyOrigin::Env("OPENROUTER_API_KEY".into())),
                ("venice", &KeyOrigin::Env("VENICE_API_KEY".into())),
                ("lab", &KeyOrigin::Missing),
            ]
        );
        assert!(!format!("{status:?}").contains("secret"));
        assert_eq!(provider_kind(&cfg, "lab"), ProviderType::OpenaiCompatible);
        assert_eq!(provider_kind(&cfg, "openai"), ProviderType::Openai);
        assert_eq!(provider_kind(&cfg, "venice"), ProviderType::Venice);
        assert!(check_provider("work-proxy").is_ok());
        assert!(check_provider("a b").is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn rules_are_checked_as_the_engine_reads_them() {
        assert_eq!(rule_check("bash(cargo test*)"), Ok(()));
        assert!(rule_check("read").is_ok() && rule_check("*").is_ok());
        assert_eq!(
            rule_check("bash(cargo test"),
            Err("missing `)` at the end of `bash(cargo test`".into())
        );
        for bad in ["", "  ", "(src/**)", "cargo test*"] {
            assert!(rule_check(bad).is_err(), "{bad}");
        }
    }
}
