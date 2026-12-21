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
    self, ConfigReloaded, ErrorKind, KeyChecked, KeyList, KeyParams, KeySet, KeySource, KeyStatus,
    KeymapSetParams, LocalAgents, PrefsParams, Request, RpcError, RuleCheck, SettingSet, Settings,
    ThemeList,
};
use low_core::config::{ConfigError, Paths, ProviderType};
use low_core::secrets;
use low_core::settings::{self, KeyOrigin};
use low_view::{UiPrefs, theme};
use std::sync::{Arc, Mutex};

/// Package R2: answer `models.overview`, `settings.get`, `settings.set`, `settings.unset`,
/// `config.reload`, `prefs.set`, `themes.list`, `themes.get`, `keys.status`, `keys.set`,
/// `keys.remove`, `keymap.set` and `rules.check`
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
        R::SettingsUnset(p) => {
            let p = p.clone();
            blocking(move || one_at_a_time(&c, || settings_unset(&c, &p))).await
        }
        R::ConfigReload(_) => blocking(move || config_reload(&c)).await,
        R::KeymapSet(p) => {
            let p = p.clone();
            blocking(move || one_at_a_time(&c, || keymap_set(&c, &p))).await
        }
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
    let (config, error) = settings::get(paths);
    Reply::ok(&Settings {
        file: file.display().to_string(),
        exists: file.exists(),
        // `f32` fields keep the digits the file has (46.7, not 46.70000076293945).
        config: wire::to_exact_value(&config),
        error,
        local_agents: local_agents(low_core::local::agents_now()),
    })
}

/// `Settings.local_agents` from `low_core::local::agents_now`: the servers this host
/// process started or adopted.
fn local_agents(now: Option<(String, u32)>) -> Option<LocalAgents> {
    now.map(|(model, agents)| LocalAgents { model, agents })
}

fn settings_set(ctx: &Ctx, p: &SettingSet) -> Reply {
    if let Some(r) = provider_model_setting(ctx, p) {
        return r;
    }
    if let Some(r) = local_model_setting(ctx, &p.key, p.model.as_deref(), Some(&p.value)) {
        return r;
    }
    if let Some(r) = crate::mcp::enabled(ctx, p) {
        return r;
    }
    let at = match settings::locate(&p.key) {
        Ok(at) => at,
        Err(e) => return bad(e),
    };
    let Some(value) = settings::toml_value(&p.value, at.float) else {
        return bad(format!(
            "settings.set {}: a value is a string, a number, a boolean or a list of them",
            p.key
        ));
    };
    if let Err(e) = settings::write(ctx.host.paths(), &at, value) {
        return config_error(e);
    }
    match ctx.host.reload_config() {
        Ok(()) => Reply::empty(),
        Err(e) => config_error(e),
    }
}

/// The key that sets a custom server's model window, as the error messages spell it.
const PROVIDER_WINDOW_HINT: &str = "providers.<id>.models.context_window";

/// The context windows `providers.<id>.models.context_window` takes, in tokens.
const WINDOW_RANGE: std::ops::RangeInclusive<u64> = 1024..=1_048_576;

/// `settings.set` of `providers.<id>.models.context_window` with `model`: the window of
/// that model on the server `[providers.<id>]`, for when the server does not report it
/// (the onboarding's server path). Written as `low_core::setup::set_model_window` does,
/// so the provider's other models keep theirs. `None` for any other key.
fn provider_model_setting(ctx: &Ctx, p: &SettingSet) -> Option<Reply> {
    let provider = match p.key.split('.').collect::<Vec<_>>().as_slice() {
        ["providers", id, "models", "context_window"] => (*id).to_string(),
        _ => return None,
    };
    let key = &p.key;
    let Some(model) = p.model.as_deref().filter(|m| !m.trim().is_empty()) else {
        return Some(bad(format!(
            "settings.set {key}: name the server's model it is for in `model`"
        )));
    };
    let tokens = match p.value.as_u64() {
        Some(n) if WINDOW_RANGE.contains(&n) => u32::try_from(n).expect("in range"),
        _ => {
            return Some(bad(format!(
                "settings.set {key}: a context window is a number of tokens from {} to {}",
                WINDOW_RANGE.start(),
                WINDOW_RANGE.end()
            )));
        }
    };
    let paths = ctx.host.paths();
    let cfg = match low_core::config::load_user(paths) {
        Ok(cfg) => cfg,
        Err(e) => return Some(config_error(e)),
    };
    if !cfg.providers.contains_key(&provider) {
        return Some(bad(format!(
            "settings.set {key}: config.toml has no [providers.{provider}]"
        )));
    }
    if let Err(e) = low_core::setup::set_model_window(paths, &provider, model, tokens) {
        return Some(config_error(e));
    }
    Some(reload(ctx))
}

/// `settings.set` and `settings.unset` of a `[[local.models]]` entry's own setting
/// (`local.models.ctx` with `model`): `None` for any other key. `value` `None` unsets it.
fn local_model_setting(
    ctx: &Ctx,
    key: &str,
    model: Option<&str>,
    value: Option<&serde_json::Value>,
) -> Option<Reply> {
    let method = if value.is_some() {
        "settings.set"
    } else {
        "settings.unset"
    };
    let field = settings::local_model_key(key);
    let model = match (field, model) {
        (None, None) => return None,
        (Some(_), Some(m)) => m,
        (Some(_), None) => {
            return Some(bad(format!(
                "{method} {key}: name the local model it is for in `model`"
            )));
        }
        (None, Some(_)) => {
            let local = settings::LOCAL_MODEL_KEYS.map(|k| format!("local.models.{k}"));
            return Some(bad(format!(
                "{method} {key}: `model` goes only with {}, or with {PROVIDER_WINDOW_HINT} in settings.set",
                local.join(" and ")
            )));
        }
    };
    let field = field.expect("matched above");
    let value = match value.map(|v| settings::toml_value(v, false)) {
        None => None,
        Some(Some(v)) => Some(v),
        Some(None) => {
            return Some(bad(format!(
                "{method} {key}: a value is a string or a number"
            )));
        }
    };
    if let Err(e) = settings::set_local_model(ctx.host.paths(), model, field, value) {
        return Some(match e {
            settings::SetError::Key(message) => bad(format!("{method} {key}: {message}")),
            settings::SetError::Config(e) => config_error(e),
        });
    }
    Some(reload(ctx))
}

/// `settings.unset`: the key, or a whole table, leaves config.toml (comments and layout
/// kept), and the host reads it again. One that is not there is no error.
fn settings_unset(ctx: &Ctx, p: &KeyParams) -> Reply {
    if let Some(r) = local_model_setting(ctx, &p.key, p.model.as_deref(), None) {
        return r;
    }
    if let Err(e) = settings::unset(ctx.host.paths(), &p.key) {
        return set_error(e);
    }
    reload(ctx)
}

/// `config.reload`: read config.toml again. When it reads, the host uses it from now on
/// and a `config_problem` event without a problem clears the banner; when it does not,
/// the answer and the event say why, and the host keeps what it read before.
fn config_reload(ctx: &Ctx) -> Reply {
    let _ = ctx.host.reload_config();
    Reply::ok(&ConfigReloaded {
        config_problem: ctx.host.config_problem(),
    })
}

/// `keymap.set`: an action's chords go to `[keys]` in config.toml, or the entry goes
/// (no `chords`: the default again). The next `hello` lists them in `keymap`.
fn keymap_set(ctx: &Ctx, p: &KeymapSetParams) -> Reply {
    use low_view::keymap::{Action, Chord};
    if Action::from_name(&p.action).is_none() {
        return bad(format!("keymap.set: no action is named {}", p.action));
    }
    // Written in the one spelling: `cmd+shift+p`, modifiers in the order cmd, ctrl, alt, shift.
    let chords = match &p.chords {
        None => None,
        Some(list) => {
            let mut out: Vec<String> = Vec::with_capacity(list.len());
            for c in list {
                match Chord::parse(c) {
                    Ok(chord) => {
                        let c = chord.to_string();
                        if !out.contains(&c) {
                            out.push(c);
                        }
                    }
                    Err(e) => return bad(format!("keymap.set: {c}: {e}")),
                }
            }
            Some(out)
        }
    };
    if let Err(e) = settings::set_keys(ctx.host.paths(), &p.action, chords.as_deref()) {
        return set_error(e);
    }
    reload(ctx)
}

fn set_error(e: settings::SetError) -> Reply {
    match e {
        settings::SetError::Key(message) => bad(message),
        settings::SetError::Config(e) => config_error(e),
    }
}

/// The host reads config.toml again after a write.
fn reload(ctx: &Ctx) -> Reply {
    match ctx.host.reload_config() {
        Ok(()) => Reply::empty(),
        Err(e) => config_error(e),
    }
}

// ---------------------------------------------------------------------------------------
// prefs.set, themes
// ---------------------------------------------------------------------------------------

fn prefs_set(ctx: &Ctx, p: &PrefsParams) -> Reply {
    let paths = ctx.host.paths();
    let file = paths.state.join("ui.toml");
    let theme = match &p.theme {
        Some(name) => match find_theme(paths, name) {
            Ok(t) => Some(t.name),
            Err(e) => return bad(e),
        },
        None => None,
    };
    // A new file starts from what is in effect now, so choosing a theme does not also
    // hide the reasoning config.toml shows.
    let shown = ctx.host.config().ui.show_thinking;
    match UiPrefs::change(&file, shown, theme, p.show_thinking) {
        Ok(()) => Reply::empty(),
        Err(e) => Reply::error(
            ErrorKind::Io,
            format!("cannot write {}: {e}", file.display()),
        ),
    }
}

fn themes_list(paths: &Paths) -> Reply {
    Reply::ok(&ThemeList {
        names: theme::names(&paths.themes_dir()),
    })
}

/// A built-in theme or `<config>/themes/<name>.toml`. Unlike the terminal's, `NO_COLOR`
/// does not turn every theme into `mono` here: the app asked for this one by name.
fn find_theme(paths: &Paths, name: &str) -> Result<low_view::Theme, String> {
    theme::find(&paths.themes_dir(), name)
}

// ---------------------------------------------------------------------------------------
// keys
// ---------------------------------------------------------------------------------------

/// The built-in providers that take a key, then those configured in `[providers]` (all but
/// Ollama, which needs none), then any other with a key in `credentials.toml`.
fn keys_status(ctx: &Ctx) -> Reply {
    let cfg = ctx.host.config();
    let keys = settings::key_status(&cfg, &ctx.keys)
        .into_iter()
        .map(|s| {
            let (source, env) = match s.origin {
                KeyOrigin::Env(var) => (KeySource::Env, Some(var)),
                KeyOrigin::Keychain => (KeySource::Keychain, None),
                KeyOrigin::File => (KeySource::File, None),
                KeyOrigin::Missing => (KeySource::Missing, None),
            };
            KeyStatus {
                search_refused: Vec::new(),
                checked: checked(ctx, &s.provider),
                provider: s.provider,
                source,
                env,
                account: None,
            }
        })
        .chain(
            // Sign-in providers: who is signed in, and where the tokens are.
            settings::account_status(&cfg, &ctx.keys).into_iter().map(
                |(provider, account, stored)| {
                    let (source, env) = match stored {
                        Some(secrets::KeySource::Keychain(_)) => (KeySource::Keychain, None),
                        Some(secrets::KeySource::File) => (KeySource::File, None),
                        Some(secrets::KeySource::Env(var)) => (KeySource::Env, Some(var)),
                        None => (KeySource::Missing, None),
                    };
                    KeyStatus {
                        checked: checked(ctx, &provider),
                        search_refused: settings::search_refused(ctx.keys.paths(), &provider),
                        provider,
                        source,
                        env,
                        account: Some(crate::jobs::wire_account(&account)),
                    }
                },
            ),
        )
        .collect();
    Reply::ok(&KeyList { keys })
}

/// The last check of `provider`'s key or sign-in (`<state>/providers.toml`).
fn checked(ctx: &Ctx, provider: &str) -> Option<KeyChecked> {
    low_core::provider_state::last_check(ctx.host.paths(), provider).map(|c| KeyChecked {
        at_ms: c.at_ms,
        ok: c.ok,
        latency_ms: c.latency_ms,
    })
}

/// A provider that signs in instead of taking a key: `keys.set` and `keys.remove` refuse it.
fn signs_in(ctx: &Ctx, provider: &str) -> Option<Reply> {
    (settings::provider_kind(&ctx.host.config(), provider) == ProviderType::Chatgpt).then(|| {
        bad(format!(
            "{provider} signs in instead of taking a key: start a `sign_in` or `sign_out` job"
        ))
    })
}

fn keys_set(ctx: &Ctx, p: &KeySet) -> Reply {
    if let Err(e) = settings::check_provider(&p.provider) {
        return bad(e);
    }
    if let Some(refused) = signs_in(ctx, &p.provider) {
        return refused;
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
    if let Err(e) = settings::check_provider(provider) {
        return bad(e);
    }
    if let Some(refused) = signs_in(ctx, provider) {
        return refused;
    }
    match ctx.keys.remove(provider) {
        Ok(_) => Reply::empty(),
        Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
    }
}

// ---------------------------------------------------------------------------------------
// rules.check
// ---------------------------------------------------------------------------------------

/// What `permissions::Rule::parse` makes of a rule ([`settings::rule_check`]).
fn rule_check(rule: &str) -> RuleCheck {
    let error = settings::rule_check(rule).err();
    RuleCheck {
        ok: error.is_none(),
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn rules_are_checked_as_the_engine_reads_them() {
        assert_eq!(
            rule_check("bash(cargo test*)"),
            RuleCheck {
                ok: true,
                error: None
            }
        );
        assert_eq!(
            rule_check("bash(cargo test").error.as_deref(),
            Some("missing `)` at the end of `bash(cargo test`")
        );
        assert!(!rule_check("(src/**)").ok);
    }

    #[test]
    fn local_agents_are_left_out_until_a_local_model_is_loaded() {
        let mut s = Settings {
            file: "config.toml".into(),
            exists: false,
            config: serde_json::json!({}),
            error: None,
            local_agents: local_agents(None),
        };
        let json = serde_json::to_value(&s).unwrap();
        assert!(json.get("local_agents").is_none(), "{json}");

        s.local_agents = local_agents(Some(("qwen3-8b".into(), 3)));
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(
            json["local_agents"],
            serde_json::json!({"model": "qwen3-8b", "agents": 3})
        );
        let back: Settings = serde_json::from_value(json).unwrap();
        assert_eq!(back, s);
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
