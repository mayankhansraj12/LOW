//! `settings.*`, `prefs.set`, `themes.*`, `keys.*`, `rules.check` and `models.overview`
//! (package R2). Keys passed to `keys.set` are never logged or echoed.
//!
//! - `settings.get` reads config.toml as the engine does, defaults filled in, and says why
//!   when it does not parse. `settings.set` takes a dotted key the schema knows, edits the
//!   file in place through `config::edit` (comments and layout kept, nothing written unless
//!   the result parses) and reloads the host's configuration.
//! - `prefs.set` writes `<state>/ui.toml`, the preferences the terminal interface shares.
//! - Themes are the built-in ones and `<config>/themes/*.toml`, each with its resolved
//!   palette, so the app can draw a custom theme exactly as the other apps do.
//! - Keys go through [`low_core::secrets::Keys`] with the host's keychain; `keys.status`
//!   says where each provider's key comes from, never what it is.
//! - `models.overview` is in [`overview`].

mod overview;

use crate::dispatch::{Ctx, Reply, wire_theme};
use crate::wire::{
    self, ErrorKind, KeyList, KeySet, KeySource, KeyStatus, PrefsParams, Request, RpcError,
    RuleCheck, SettingSet, Settings, ThemeList,
};
use low_core::config::{self, Config, ConfigError, Paths, ProviderType, edit};
use low_core::permissions::Rule;
use low_core::secrets;
use low_view::{UiPrefs, theme};
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// Package R2: answer `models.overview`, `settings.get`, `settings.set`, `prefs.set`,
/// `themes.list`, `themes.get`, `keys.status`, `keys.set`, `keys.remove` and `rules.check`
/// (`dispatch.rs` says what a handler may use).
pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    let c = ctx.clone();
    Some(match req {
        R::ModelsOverview(_) => overview::overview(ctx).await,
        R::SettingsGet(_) => blocking(move || settings_get(&c)).await,
        R::SettingsSet(p) => {
            let p = p.clone();
            blocking(move || one_at_a_time(&c, || settings_set(&c, &p))).await
        }
        R::PrefsSet(p) => {
            let p = p.clone();
            blocking(move || one_at_a_time(&c, || prefs_set(&c, &p))).await
        }
        R::ThemesList(_) => blocking(move || themes_list(c.host.paths())).await,
        R::ThemesGet(p) => {
            let name = p.name.clone();
            blocking(move || match find_theme(c.host.paths(), &name) {
                Ok(t) => Reply::ok(&wire_theme(&t)),
                Err(e) => bad(e),
            })
            .await
        }
        // The keychain may block: it can ask the user for access.
        R::KeysStatus(_) => blocking(move || keys_status(&c)).await,
        R::KeysSet(p) => {
            let p = p.clone();
            blocking(move || one_at_a_time(&c, || keys_set(&c, &p))).await
        }
        R::KeysRemove(p) => {
            let provider = p.provider.clone();
            blocking(move || one_at_a_time(&c, || keys_remove(&c, &provider))).await
        }
        R::RulesCheck(p) => Reply::ok(&rule_check(&p.rule)),
        _ => return None,
    })
}

/// Run `f` on the blocking pool: these requests read and write files and the keychain.
async fn blocking(f: impl FnOnce() -> Reply + Send + 'static) -> Reply {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|e| Reply::error(ErrorKind::Io, format!("the request stopped: {e}")))
}

/// Requests other than a session's run at once, but this host's edits of config.toml,
/// `ui.toml` and `credentials.toml` take turns: each reads a whole file, changes it and
/// writes it back, so two at once could lose one of them.
#[derive(Default)]
struct Edits(Mutex<()>);

fn one_at_a_time(ctx: &Ctx, edit: impl FnOnce() -> Reply) -> Reply {
    let edits = ctx.state::<Edits>();
    let _turn = edits.0.lock().unwrap_or_else(|e| e.into_inner());
    edit()
}

fn bad(message: impl Into<String>) -> Reply {
    Reply::err(RpcError::bad_params(message))
}

/// A config error as the client sees it: the file did not parse (`bad_params`) or could
/// not be read or written (`io`).
fn config_error(e: ConfigError) -> Reply {
    match e {
        ConfigError::Parse { .. } => bad(e.to_string()),
        ConfigError::Io { .. } => Reply::error(ErrorKind::Io, e.to_string()),
    }
}

// ---------------------------------------------------------------------------------------
// settings.get, settings.set
// ---------------------------------------------------------------------------------------

fn settings_get(ctx: &Ctx) -> Reply {
    let paths = ctx.host.paths();
    let file = paths.config_file();
    let (config, error) = match config::load_user(paths) {
        Ok(c) => (c, None),
        Err(e) => (Config::default(), Some(e.to_string())),
    };
    Reply::ok(&Settings {
        file: file.display().to_string(),
        exists: file.exists(),
        // `f32` fields keep the digits the file has (46.7, not 46.70000076293945).
        config: wire::to_exact_value(&config),
        error,
    })
}

fn settings_set(ctx: &Ctx, p: &SettingSet) -> Reply {
    let at = match setting(&p.key) {
        Ok(at) => at,
        Err(e) => return bad(e),
    };
    let Some(value) = toml_value(&p.value, at.float) else {
        return bad(format!(
            "settings.set {}: a value is a string, a number, a boolean or a list of them",
            p.key
        ));
    };
    if let Err(e) = edit::set_value(ctx.host.paths(), at.table.as_deref(), &at.key, value) {
        return config_error(e);
    }
    match ctx.host.reload_config() {
        Ok(()) => Reply::empty(),
        Err(e) => config_error(e),
    }
}

/// Where a dotted key lives in config.toml.
#[derive(Debug, PartialEq)]
struct Setting {
    /// The table (`permissions`, `app.notify`, `providers.lab`); `None` at the top level.
    table: Option<String>,
    key: String,
    /// The schema holds a float here, so a whole number is written as one (`15.0`).
    float: bool,
}

/// The fields of a `[providers.<id>]` table that take one value.
const PROVIDER_FIELDS: [&str; 3] = ["type", "base_url", "api_key_env"];

/// Check `key` against the schema: every key of the default configuration, a provider's
/// fields, and its headers (`providers.lab.headers.x-team`).
fn setting(key: &str) -> Result<Setting, String> {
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
        ["providers", _, field] if PROVIDER_FIELDS.contains(field) => Value::String(String::new()),
        ["providers", _, "headers", _] => Value::String(String::new()),
        ["providers", ..] => return Err(unknown()),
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

/// A JSON value as TOML: a string, a number, a boolean, or a list of them.
fn toml_value(v: &Value, float: bool) -> Option<toml::Value> {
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

// ---------------------------------------------------------------------------------------
// prefs.set, themes
// ---------------------------------------------------------------------------------------

fn prefs_set(ctx: &Ctx, p: &PrefsParams) -> Reply {
    let paths = ctx.host.paths();
    let file = paths.state.join("ui.toml");
    // A new file starts from what is in effect now, so choosing a theme does not also
    // hide the reasoning config.toml shows.
    let mut prefs = if file.exists() {
        UiPrefs::load(&file)
    } else {
        UiPrefs {
            theme: None,
            show_thinking: ctx.host.config().ui.show_thinking,
        }
    };
    if let Some(name) = &p.theme {
        match find_theme(paths, name) {
            Ok(t) => prefs.theme = Some(t.name),
            Err(e) => return bad(e),
        }
    }
    if let Some(show) = p.show_thinking {
        prefs.show_thinking = show;
    }
    let write = || -> std::io::Result<()> {
        let text = toml::to_string(&prefs).map_err(std::io::Error::other)?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&file, text)
    };
    match write() {
        Ok(()) => Reply::empty(),
        Err(e) => Reply::error(
            ErrorKind::Io,
            format!("cannot write {}: {e}", file.display()),
        ),
    }
}

/// A name a custom theme file can have: no folders, nothing hidden.
fn theme_file_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\'])
}

fn themes_list(paths: &Paths) -> Reply {
    let mut names: Vec<String> = theme::BUILTIN.iter().map(|s| s.to_string()).collect();
    // A file named like a built-in theme (or its alias) is never loaded, so not listed.
    let mut custom: Vec<String> = theme::available(&paths.themes_dir())
        .into_iter()
        .filter(|n| theme::builtin(n).is_none() && theme_file_name(n))
        .collect();
    custom.sort();
    custom.dedup();
    names.extend(custom);
    Reply::ok(&ThemeList { names })
}

/// A built-in theme or `<config>/themes/<name>.toml`. Unlike the terminal's, `NO_COLOR`
/// does not turn every theme into `mono` here: the app asked for this one by name.
fn find_theme(paths: &Paths, name: &str) -> Result<low_view::Theme, String> {
    if let Some(t) = theme::builtin(name) {
        return Ok(t);
    }
    let dir = paths.themes_dir();
    let unknown = || {
        format!(
            "unknown theme `{name}` (built-in: {}; custom themes go in {})",
            theme::BUILTIN.join(", "),
            dir.display()
        )
    };
    if !theme_file_name(name) {
        return Err(unknown());
    }
    let path = dir.join(format!("{name}.toml"));
    let text = std::fs::read_to_string(&path).map_err(|_| unknown())?;
    theme::parse(name, &text).map_err(|e| format!("{}: {e}", path.display()))
}

// ---------------------------------------------------------------------------------------
// keys
// ---------------------------------------------------------------------------------------

/// Built-in providers that take a key, in the order `keys.status` lists them.
const KEYED: [&str; 3] = ["anthropic", "openai", "openrouter"];

/// Letters, digits, `-` and `_`: a provider id as config.toml and the keychain file it.
fn check_provider(id: &str) -> Result<(), String> {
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

/// The built-in providers that take a key, then those configured in `[providers]` (all but
/// Ollama, which needs none), then any other with a key in `credentials.toml`.
fn keys_status(ctx: &Ctx) -> Reply {
    let cfg = ctx.host.config();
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
        if !KEYED.contains(&id.as_str()) && pc.kind != ProviderType::Ollama {
            providers.push((id.clone(), pc.kind, pc.api_key_env.clone()));
        }
    }
    for id in saved_in_file(ctx.host.paths()) {
        if !providers.iter().any(|(p, ..)| *p == id) {
            let kind = secrets::builtin_kind(&id).unwrap_or(ProviderType::OpenaiCompatible);
            providers.push((id, kind, None));
        }
    }
    let keys = providers
        .into_iter()
        .map(|(provider, kind, env)| {
            // The key itself is dropped here; only where it was found is kept.
            let (source, env) = match ctx.keys.lookup(&provider, kind, env.as_deref()) {
                Some((_, secrets::KeySource::Env(var))) => (KeySource::Env, Some(var)),
                Some((_, secrets::KeySource::Keychain(_))) => (KeySource::Keychain, None),
                Some((_, secrets::KeySource::File)) => (KeySource::File, None),
                None => (KeySource::Missing, None),
            };
            KeyStatus {
                provider,
                source,
                env,
            }
        })
        .collect();
    Reply::ok(&KeyList { keys })
}

fn keys_set(ctx: &Ctx, p: &KeySet) -> Reply {
    if let Err(e) = check_provider(&p.provider) {
        return bad(e);
    }
    if p.key.trim().is_empty() {
        return bad("keys.set: the key is empty");
    }
    match ctx.keys.save(&p.provider, &p.key) {
        Ok(secrets::Saved::File {
            keychain_error: Some(e),
            ..
        }) => {
            tracing::warn!(
                "the keychain did not take the {} key ({e}); it is in credentials.toml",
                p.provider
            );
            Reply::empty()
        }
        Ok(_) => Reply::empty(),
        // The error names the file, never the key.
        Err(e) => Reply::error(
            ErrorKind::Io,
            format!("cannot save the {} key: {e}", p.provider),
        ),
    }
}

fn keys_remove(ctx: &Ctx, provider: &str) -> Reply {
    if let Err(e) = check_provider(provider) {
        return bad(e);
    }
    match ctx.keys.remove(provider) {
        Ok(_) => Reply::empty(),
        Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
    }
}

// ---------------------------------------------------------------------------------------
// rules.check
// ---------------------------------------------------------------------------------------

/// What `permissions::Rule::parse` makes of a rule, with the reason when it refuses it. A
/// rule that parses but names no tool would never match anything, so it fails too.
fn rule_check(rule: &str) -> RuleCheck {
    let s = rule.trim();
    let example = "a rule looks like `bash(cargo test*)`, `edit(src/**)` or `read`";
    let error = match Rule::parse(s) {
        None if s.is_empty() => Some(format!("the rule is empty; {example}")),
        // The parser refuses only an opening `(` without a `)` at the end.
        None => Some(format!("missing `)` at the end of `{s}`")),
        Some(r) if r.tool.is_empty() => Some(format!("`{s}` names no tool; {example}")),
        Some(r) if r.tool.contains(char::is_whitespace) => {
            Some(format!("`{}` is not a tool name; {example}", r.tool))
        }
        Some(_) => None,
    };
    RuleCheck {
        ok: error.is_none(),
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    #[test]
    fn settings_are_dotted_paths_the_schema_knows() {
        let s = |key: &str| setting(key).map(|s| (s.table, s.key, s.float));
        assert_eq!(
            s("default_model"),
            Ok((None, "default_model".into(), false))
        );
        assert_eq!(
            s("permissions.default_mode"),
            Ok((Some("permissions".into()), "default_mode".into(), false))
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
        for bad in [
            "",
            "ui.",
            "context.frobnicate",
            "providers.lab.api_key",
            "providers.lab",
            "ui.theme.dark",
            "default model",
            "local.models.0.id",
        ] {
            assert!(setting(bad).is_err(), "{bad}");
        }
        let e = setting("context").unwrap_err();
        assert!(e.contains("is a table") && e.contains("context."), "{e}");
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
    }

    #[test]
    fn rules_are_checked_as_the_engine_reads_them() {
        assert_eq!(
            rule_check("bash(cargo test*)"),
            RuleCheck {
                ok: true,
                error: None
            }
        );
        assert!(rule_check("read").ok && rule_check("*").ok);
        assert_eq!(
            rule_check("bash(cargo test").error.as_deref(),
            Some("missing `)` at the end of `bash(cargo test`")
        );
        for bad in ["", "  ", "(src/**)", "cargo test*"] {
            assert!(!rule_check(bad).ok, "{bad}");
        }
    }

    #[test]
    fn theme_names_stay_in_the_themes_folder() {
        let paths = Paths::from_env(
            |k| (k == "LOW_HOME").then(|| PathBuf::from("/nonexistent/low")),
            None,
        );
        assert_eq!(find_theme(&paths, "light").unwrap().name, "low-light");
        for bad in ["../secret", ".hidden", "a/b", ""] {
            let e = find_theme(&paths, bad).unwrap_err();
            assert!(e.contains("unknown theme"), "{bad}: {e}");
        }
    }
}
