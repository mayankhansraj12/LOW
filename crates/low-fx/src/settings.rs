//! Settings' reads and writes, as `low-app/src/effects.rs` runs them, without the window.

use crate::Env;
use low_core::config::Paths;
use low_core::config::ProviderType;
use low_core::settings::{self, KeyOrigin};
use low_types::JobSpec;
use low_view::app::settings::{
    AccountRow, Facts, KeyChecked, KeyFrom, KeyRow, Loaded, SettingsEffect, SettingsJob,
    SettingsOutcome,
};
use low_view::app::{ApiKey, CloudProvider, Effect, Outcome};
use std::path::PathBuf;

/// The kind of provider onboarding's choice is.
pub(crate) fn cloud_kind(p: CloudProvider) -> ProviderType {
    match p {
        CloudProvider::ChatGpt => ProviderType::Chatgpt,
        CloudProvider::Anthropic => ProviderType::Anthropic,
        CloudProvider::OpenAi => ProviderType::Openai,
        CloudProvider::OpenRouter => ProviderType::Openrouter,
        CloudProvider::Venice => ProviderType::Venice,
    }
}

/// Check the key the host finds for a provider, as a job. The key goes to the job only:
/// it is never in an outcome, an event or a log.
pub(crate) fn test_key(env: &Env, provider: String) -> Outcome {
    let cfg = env.host.config();
    let kind = settings::provider_kind(&cfg, &provider);
    let var = cfg
        .providers
        .get(&provider)
        .and_then(|p| p.api_key_env.clone());
    let job = SettingsJob::KeyTest(provider.clone());
    Outcome::Settings(match env.keys.lookup(&provider, kind, var.as_deref()) {
        Some((key, _)) => SettingsOutcome::JobStarted {
            id: env.host.start_job(JobSpec::ValidateKey {
                provider,
                key: key.expose().to_string(),
            }),
            job,
        },
        None => SettingsOutcome::JobFailed {
            job,
            error: "No key is saved for this provider.".into(),
        },
    })
}

/// Save a key: the keychain when there is one, otherwise the private credentials file.
fn store_key(env: &Env, provider: &str, key: &ApiKey) -> Result<(), String> {
    env.keys
        .save(provider, key.trimmed())
        .map(|_| ())
        .map_err(|e| format!("Could not save the key: {e}"))
}

/// `[providers.<name>]` for an OpenAI-compatible server, and its key if it needs one.
fn add_provider(env: &Env, name: &str, base_url: &str, key: Option<&ApiKey>) -> Result<(), String> {
    low_core::setup::add_compatible_provider(
        env.host.paths(),
        &env.keys,
        name,
        base_url,
        key.map(ApiKey::trimmed),
    )
    .map(|_| ())
    .map_err(|e| format!("{e:#}"))
}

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
    let show_thinking = if low_view::UiPrefs::sets_thinking(&prefs_file) {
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
        Effect::Settings(E::SetKeys { action, chords }) => {
            let result = match low_view::keymap::Action::from_name(&action) {
                None => Err(format!("No action is named {action}.")),
                Some(_) => {
                    settings::set_keys(paths, &action, chords.as_deref()).map_err(|e| e.to_string())
                }
            };
            let result = reload(result);
            let value = serde_json::to_value(&host.config().keys).unwrap_or_default();
            SettingsOutcome::Saved {
                key: "keys".into(),
                value,
                result,
            }
        }
        Effect::Settings(E::SaveKey { provider, key }) => {
            let result =
                settings::check_provider(&provider).and_then(|()| store_key(env, &provider, &key));
            SettingsOutcome::KeySaved { provider, result }
        }
        Effect::Settings(E::RemoveKey(provider)) => {
            let result = settings::check_provider(&provider).and_then(|()| {
                env.keys
                    .remove(&provider)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            });
            SettingsOutcome::KeyRemoved { provider, result }
        }
        Effect::Settings(E::SaveServer {
            name,
            address,
            key,
            new,
        }) => {
            let result = if new {
                add_provider(env, &name, &address, key.as_ref())
            } else {
                settings::set(
                    paths,
                    &format!("providers.{name}.base_url"),
                    toml::Value::String(address),
                )
                .map_err(|e| e.to_string())
                .and_then(|()| match &key {
                    Some(k) => store_key(env, &name, k),
                    None => Ok(()),
                })
            };
            let result =
                reload(result).map(|()| serde_json::to_value(host.config()).unwrap_or_default());
            SettingsOutcome::ServerSaved { name, result }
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
        other => return write_setup(env, other),
    };
    Some(Outcome::Settings(o))
}

/// Onboarding's and the model manager's writes to config.toml and the keys.
fn write_setup(env: &Env, effect: Effect) -> Option<Outcome> {
    let host = &env.host;
    let paths = host.paths();
    let reload =
        |r: Result<(), String>| r.and_then(|()| host.reload_config().map_err(|e| e.to_string()));
    Some(match effect {
        Effect::StoreKey { provider, key } => Outcome::KeyStored(store_key(env, &provider, &key)),
        Effect::AddProvider {
            name,
            base_url,
            key,
        } => Outcome::ProviderAdded(reload(add_provider(env, &name, &base_url, key.as_ref()))),
        Effect::AddLocalModel(path) => {
            let r = low_core::setup::add_local_file(paths, &path).map_err(|e| format!("{e:#}"));
            if r.is_ok() {
                let _ = host.reload_config();
            }
            Outcome::LocalAdded(r)
        }
        Effect::SetDefaultModel(model) => Outcome::DefaultModelSet(
            reload(low_core::setup::set_default_model(paths, &model).map_err(|e| e.to_string()))
                .map(|()| model),
        ),
        Effect::SetServerBinary(path) => Outcome::ServerBinarySet(reload(
            low_core::setup::set_server_binary(paths, &path).map_err(|e| format!("{e:#}")),
        )),
        Effect::SetDefaultMode(mode) => Outcome::DefaultModeSet(reload(
            low_core::config::edit::set_string(
                paths,
                Some("permissions"),
                "default_mode",
                mode.as_str(),
            )
            .map_err(|e| e.to_string()),
        )),
        Effect::SetModelWindow {
            provider,
            model,
            tokens,
        } => Outcome::ProviderAdded(reload(
            low_core::setup::set_model_window(paths, &provider, &model, tokens)
                .map_err(|e| e.to_string()),
        )),
        Effect::ChangeLocalModel { model, change } => {
            use low_view::app::LocalModelChange;
            let (key, value) = match change {
                LocalModelChange::Context(ctx) => ("ctx", toml::Value::Integer(ctx.into())),
                LocalModelChange::KvCache(kv) => ("kv", toml::Value::String(kv)),
            };
            let written = settings::set_local_model(paths, &model, key, Some(value))
                .map_err(|e| e.to_string());
            Outcome::LocalModelChanged {
                result: reload(written),
                model,
            }
        }
        _ => return None,
    })
}
