//! Settings' reads and writes, as `low-app/src/effects.rs` runs them, without the window.

use crate::Env;
use low_core::config::Paths;
use low_core::settings::{self, KeyOrigin};
use low_view::app::settings::{
    AccountRow, Facts, KeyChecked, KeyFrom, KeyRow, Loaded, SettingsEffect, SettingsOutcome,
};
use low_view::app::{Effect, Outcome};
use std::path::PathBuf;

/// Where each provider's key comes from, never the key.
pub(crate) fn key_rows(
    cfg: &low_core::config::Config,
    keys: &low_core::secrets::Keys,
    paths: &Paths,
) -> Vec<KeyRow> {
    settings::key_status(cfg, keys)
        .into_iter()
        .map(|k| KeyRow {
            checked: low_core::provider_state::last_check(paths, &k.provider).map(|c| KeyChecked {
                at_ms: c.at_ms,
                ok: c.ok,
                latency_ms: c.latency_ms,
            }),
            provider: k.provider,
            from: match k.origin {
                KeyOrigin::Env(var) => KeyFrom::Env(var),
                KeyOrigin::Keychain => KeyFrom::Keychain,
                KeyOrigin::File => KeyFrom::File,
                KeyOrigin::Missing => KeyFrom::Missing,
            },
        })
        .collect()
}

/// Who is signed in to the providers that sign in, and where their tokens are; never a
/// token.
pub(crate) fn account_rows(
    cfg: &low_core::config::Config,
    keys: &low_core::secrets::Keys,
) -> Vec<AccountRow> {
    use low_core::secrets::KeySource;
    settings::account_status(cfg, keys)
        .into_iter()
        .map(|(provider, account, source)| AccountRow {
            search_refused: settings::search_refused(keys.paths(), &provider),
            provider,
            account,
            stored: source.map(|s| match s {
                KeySource::Env(var) => KeyFrom::Env(var),
                KeySource::Keychain(_) => KeyFrom::Keychain,
                KeySource::File => KeyFrom::File,
            }),
        })
        .collect()
}

fn env_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

/// A program on the `PATH`.
fn on_path(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(&exe))
        .find(|p| p.is_file())
}

/// Everything Settings shows: config.toml, the keys, the themes, what is known of this
/// computer, and where each value comes from.
pub(crate) fn load(env: &Env) -> Loaded {
    let host = &env.host;
    let paths = host.paths();
    let (cfg, error) = settings::get(paths);
    let themes_dir = paths.themes_dir();
    let themes: Vec<low_view::Theme> = low_view::theme::names(&themes_dir)
        .iter()
        .filter_map(|n| low_view::theme::find(&themes_dir, n).ok())
        .collect();
    let prefs_file = paths.state.join("ui.toml");
    let prefs = low_view::UiPrefs::load(&prefs_file);
    let no_color = env_set("NO_COLOR");
    let chosen = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
    let theme = if no_color {
        "mono".to_string()
    } else {
        low_view::theme::find(&themes_dir, &chosen)
            .map(|t| t.name)
            .unwrap_or_else(|_| "low-dark".into())
    };
    let show_thinking = if prefs_file.exists() {
        prefs.show_thinking
    } else {
        cfg.ui.show_thinking
    };
    let configured: Vec<&std::path::Path> =
        cfg.local.server_binary.as_deref().into_iter().collect();
    let facts = Facts {
        no_color,
        hf_token: env_set("HF_TOKEN"),
        // The program that is running: in the terminal, that is the `low` command.
        low_command: std::env::current_exe()
            .ok()
            .or_else(|| on_path("low"))
            .map(|p| Paths::pretty(&p)),
        server_binary: low_local::binary::discover(&configured).map(|p| Paths::pretty(&p)),
        total_ram_mib: None,
        config_file: paths.config_file().display().to_string(),
        themes_dir: themes_dir.display().to_string(),
        sessions_dir: paths.sessions_dir().display().to_string(),
        logs_dir: paths.logs_dir().display().to_string(),
        models_dir: paths.models_dir().display().to_string(),
        credentials_file: "credentials.toml".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        missing: host
            .projects()
            .into_iter()
            .filter(|p| !p.path.is_dir())
            .map(|p| p.id)
            .collect(),
        sandbox: Some(host.sandbox_status()),
        releases: host.has_releases(),
    };
    let mut layers = settings::layers(paths, env.project.as_deref());
    layers.flags = env.flags.clone();
    Loaded {
        config: serde_json::to_value(&cfg).unwrap_or_default(),
        error,
        keys: key_rows(&cfg, &env.keys, paths),
        accounts: account_rows(&cfg, &env.keys),
        themes,
        theme,
        show_thinking,
        facts,
        layers,
    }
}

/// One write, then the host reads its configuration again.
pub(crate) fn write(env: &Env, effect: Effect) -> Option<Outcome> {
    use SettingsEffect as E;
    let host = &env.host;
    let paths = host.paths();
    let reload =
        |r: Result<(), String>| r.and_then(|()| host.reload_config().map_err(|e| e.to_string()));
    let o = match effect {
        Effect::ReloadConfig => {
            let _ = host.reload_config();
            return None;
        }
        Effect::Settings(E::Set { key, value }) => {
            let result = match settings::toml_value(&value, false) {
                Some(v) => settings::set(paths, &key, v).map_err(|e| e.to_string()),
                None => Err(format!("{key} cannot be taken out of config.toml here.")),
            };
            SettingsOutcome::Saved {
                key,
                value,
                result: reload(result),
            }
        }
        Effect::Settings(E::Unset(key)) => {
            let result = reload(settings::unset(paths, &key).map_err(|e| e.to_string()));
            // What is in effect now: the default, or for a table such as `keys`, itself.
            let config = serde_json::to_value(host.config()).unwrap_or_default();
            let value = key
                .split('.')
                .try_fold(&config, |v, part| v.get(part))
                .cloned()
                .unwrap_or_default();
            SettingsOutcome::Saved { key, value, result }
        }
        Effect::Settings(E::SetIn { scope, key, value }) => {
            let project = env.project.as_deref();
            let result = match settings::toml_value(&value, false) {
                Some(v) => {
                    settings::set_in(paths, scope, project, &key, v).map_err(|e| e.to_string())
                }
                None => Err(format!("{key} cannot be written this way.")),
            };
            let result = reload(result).map(|()| settings::layers(paths, project));
            SettingsOutcome::SavedIn { scope, key, result }
        }
        Effect::Settings(E::UnsetIn { scope, key }) => {
            let project = env.project.as_deref();
            let result = settings::unset_in(paths, scope, project, &key).map_err(|e| e.to_string());
            let result = reload(result).map(|()| settings::layers(paths, project));
            SettingsOutcome::SavedIn { scope, key, result }
        }
        Effect::Settings(E::Prefs {
            theme,
            show_thinking,
        }) => {
            let file = paths.state.join("ui.toml");
            let themes_dir = paths.themes_dir();
            let result = theme
                .map(|n| low_view::theme::find(&themes_dir, &n).map(|t| t.name))
                .transpose()
                .and_then(|theme| {
                    let shown = host.config().ui.show_thinking;
                    low_view::UiPrefs::change(&file, shown, theme, show_thinking)
                        .map_err(|e| format!("Cannot write {}: {e}", file.display()))
                });
            SettingsOutcome::Prefs(result)
        }
        _ => return None,
    };
    Some(Outcome::Settings(o))
}
