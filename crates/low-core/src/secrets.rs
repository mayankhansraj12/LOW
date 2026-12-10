//! API keys. A key is looked up in the provider's environment variable, then in the OS
//! keychain (service `low`, account = the provider id), then in
//! `<config>/credentials.toml` (mode 0600). Saving puts it in the keychain when there is
//! one, and in the credentials file otherwise.
//!
//! The keychain is used only once a program asks for it with [`use_os_keychain`], so
//! tests never touch the real one; they pass a [`MemoryKeyStore`] to [`Keys`] instead.
//! Keys never live in `config.toml` and are never logged.

use crate::config::{Paths, ProviderConfig, ProviderType};
use low_providers::http::Secret;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

/// Conventional environment variable for a provider type.
pub fn default_env_var(kind: ProviderType, provider_id: &str) -> Option<String> {
    let v = match kind {
        ProviderType::Anthropic => "ANTHROPIC_API_KEY",
        ProviderType::Openai => "OPENAI_API_KEY",
        ProviderType::Openrouter => "OPENROUTER_API_KEY",
        ProviderType::Venice => "VENICE_API_KEY",
        // ChatGPT signs in; it takes no API key.
        ProviderType::LlamaServer | ProviderType::Ollama | ProviderType::Chatgpt => return None,
        ProviderType::OpenaiCompatible => {
            return match provider_id {
                "groq" => Some("GROQ_API_KEY".into()),
                "together" => Some("TOGETHER_API_KEY".into()),
                "deepseek" => Some("DEEPSEEK_API_KEY".into()),
                "mistral" => Some("MISTRAL_API_KEY".into()),
                _ => None,
            };
        }
    };
    Some(v.to_string())
}

/// Built-in provider ids and their types (used when no `[providers.<id>]` exists).
pub fn builtin_kind(provider_id: &str) -> Option<ProviderType> {
    Some(match provider_id {
        "anthropic" => ProviderType::Anthropic,
        "openai" => ProviderType::Openai,
        "openrouter" => ProviderType::Openrouter,
        "venice" => ProviderType::Venice,
        "ollama" => ProviderType::Ollama,
        "chatgpt" => ProviderType::Chatgpt,
        _ => return None,
    })
}

/// Where a key was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeySource {
    /// This environment variable.
    Env(String),
    /// The OS keychain, named for messages (e.g. "the macOS Keychain").
    Keychain(String),
    /// `credentials.toml`.
    File,
}

/// Why the keychain could not be used.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeyStoreError {
    /// There is none here (no Secret Service running, or an unsupported system); keys go
    /// to the credentials file as if no keychain had been asked for.
    #[error("{0}")]
    Unavailable(String),
    /// It is there but failed: locked, access denied, or another error.
    #[error("{0}")]
    Failed(String),
}

/// Somewhere to keep keys besides the environment and the credentials file.
pub trait KeyStore: Send + Sync {
    /// For messages, e.g. "the macOS Keychain".
    fn name(&self) -> &str;
    /// Whether there is a keychain to use (this may connect to the keychain service).
    fn available(&self) -> bool {
        true
    }
    /// The key saved for `provider`; `Ok(None)` when there is none.
    fn get(&self, provider: &str) -> Result<Option<String>, KeyStoreError>;
    fn set(&self, provider: &str, key: &str) -> Result<(), KeyStoreError>;
    /// Remove the key; `Ok(false)` when there was none.
    fn delete(&self, provider: &str) -> Result<bool, KeyStoreError>;
}

/// The service name keys are filed under in the OS keychain.
pub const KEYCHAIN_SERVICE: &str = "low";

/// The system's credential store: Keychain Services on macOS, Credential Manager on
/// Windows, and the Secret Service (GNOME Keyring, KWallet) elsewhere.
pub struct OsKeychain;

impl OsKeychain {
    fn entry(provider: &str) -> Result<keyring::Entry, KeyStoreError> {
        keyring::Entry::new(KEYCHAIN_SERVICE, provider).map_err(keychain_error)
    }
}

/// Only the message: some keyring errors carry the stored bytes, which must not leak.
fn keychain_error(e: keyring::Error) -> KeyStoreError {
    match e {
        keyring::Error::NoDefaultStore => {
            KeyStoreError::Unavailable("no system keychain is available".into())
        }
        other => KeyStoreError::Failed(other.to_string()),
    }
}

impl KeyStore for OsKeychain {
    fn name(&self) -> &str {
        if cfg!(target_os = "macos") {
            "the macOS Keychain"
        } else if cfg!(windows) {
            "Windows Credential Manager"
        } else {
            "the system keyring"
        }
    }

    fn available(&self) -> bool {
        keyring::Entry::store_status().is_ok()
    }

    fn get(&self, provider: &str) -> Result<Option<String>, KeyStoreError> {
        match Self::entry(provider)?.get_password() {
            Ok(k) => Ok(Some(k)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keychain_error(e)),
        }
    }

    fn set(&self, provider: &str, key: &str) -> Result<(), KeyStoreError> {
        Self::entry(provider)?
            .set_password(key)
            .map_err(keychain_error)
    }

    fn delete(&self, provider: &str) -> Result<bool, KeyStoreError> {
        match Self::entry(provider)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(e) => Err(keychain_error(e)),
        }
    }
}

/// Keys in memory: a stand-in for the OS keychain in tests.
#[derive(Default)]
pub struct MemoryKeyStore {
    keys: Mutex<BTreeMap<String, String>>,
    fail: Option<KeyStoreError>,
}

impl MemoryKeyStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// A keychain that fails every call, like a locked one.
    pub fn broken() -> Self {
        Self {
            fail: Some(KeyStoreError::Failed("the test keychain is locked".into())),
            ..Self::default()
        }
    }

    /// No keychain at all, like Linux without a Secret Service.
    pub fn unavailable() -> Self {
        Self {
            fail: Some(KeyStoreError::Unavailable("no test keychain".into())),
            ..Self::default()
        }
    }

    /// What is saved for `provider` (for assertions).
    pub fn saved(&self, provider: &str) -> Option<String> {
        self.keys.lock().unwrap().get(provider).cloned()
    }

    fn check(&self) -> Result<(), KeyStoreError> {
        match &self.fail {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }
}

impl KeyStore for MemoryKeyStore {
    fn name(&self) -> &str {
        "the test keychain"
    }

    fn available(&self) -> bool {
        !matches!(self.fail, Some(KeyStoreError::Unavailable(_)))
    }

    fn get(&self, provider: &str) -> Result<Option<String>, KeyStoreError> {
        self.check()?;
        Ok(self.saved(provider))
    }

    fn set(&self, provider: &str, key: &str) -> Result<(), KeyStoreError> {
        self.check()?;
        self.keys
            .lock()
            .unwrap()
            .insert(provider.to_string(), key.to_string());
        Ok(())
    }

    fn delete(&self, provider: &str) -> Result<bool, KeyStoreError> {
        self.check()?;
        Ok(self.keys.lock().unwrap().remove(provider).is_some())
    }
}

static DEFAULT_STORE: RwLock<Option<Arc<dyn KeyStore>>> = RwLock::new(None);

/// The keychain that [`lookup`], [`store`] and [`remove`] use: none until a program
/// calls [`use_os_keychain`] (or sets one).
pub fn default_store() -> Option<Arc<dyn KeyStore>> {
    DEFAULT_STORE.read().map(|s| s.clone()).unwrap_or(None)
}

pub fn set_default_store(store: Option<Arc<dyn KeyStore>>) {
    if let Ok(mut s) = DEFAULT_STORE.write() {
        *s = store;
    }
}

/// `LOW_KEYCHAIN=off` (or `0`, `no`, `false`, `file`) keeps keys in credentials.toml.
fn keychain_wanted(setting: Option<&str>) -> bool {
    !matches!(
        setting.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("off" | "0" | "no" | "false" | "file")
    )
}

/// Whether keys go to the OS keychain: not when config.toml says `[secrets] store =
/// "file"`, nor when `LOW_KEYCHAIN` (`env`) turns it off. A config.toml that does not load
/// leaves the keychain on, as before.
pub fn keychain_on(paths: &Paths, env: Option<&str>) -> bool {
    let file = crate::config::load_user(paths)
        .is_ok_and(|c| c.secrets.store == crate::config::SecretStore::File);
    !file && keychain_wanted(env)
}

/// Use the OS keychain from now on, unless `LOW_KEYCHAIN=off` or config.toml says
/// `[secrets] store = "file"`. Programs call this once at startup; it does not touch the
/// keychain until a key is needed. Returns whether it is on.
pub fn use_os_keychain(paths: &Paths) -> bool {
    let on = keychain_on(paths, std::env::var("LOW_KEYCHAIN").ok().as_deref());
    set_default_store(on.then(|| Arc::new(OsKeychain) as Arc<dyn KeyStore>));
    on
}

/// Where a key was saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    /// In the OS keychain (named for messages).
    Keychain(String),
    /// In `credentials.toml`; `keychain_error` says why the keychain was not used.
    File {
        path: PathBuf,
        keychain_error: Option<String>,
    },
}

impl Saved {
    /// "the macOS Keychain", or "~/.config/low/credentials.toml (readable only by you)".
    pub fn describe(&self) -> String {
        match self {
            Saved::Keychain(name) => name.clone(),
            Saved::File { path, .. } => format!("{} (readable only by you)", Paths::pretty(path)),
        }
    }
}

fn credentials_path(paths: &Paths) -> PathBuf {
    paths.config.join("credentials.toml")
}

fn read_credentials(paths: &Paths) -> BTreeMap<String, toml::Table> {
    std::fs::read_to_string(credentials_path(paths))
        .ok()
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_credentials(paths: &Paths, creds: &BTreeMap<String, toml::Table>) -> std::io::Result<()> {
    std::fs::create_dir_all(&paths.config)?;
    let path = credentials_path(paths);
    let text = format!(
        "# API keys for LOW. Keep this file private (it is created readable only by you).\n{}",
        toml::to_string(creds).map_err(std::io::Error::other)?
    );
    let tmp = path.with_extension("toml.tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        use std::io::Write;
        let mut f = opts.open(&tmp)?;
        f.write_all(text.as_bytes())?;
    }
    std::fs::rename(tmp, path)
}

fn remove_from_file(paths: &Paths, provider_id: &str) -> std::io::Result<bool> {
    let mut creds = read_credentials(paths);
    let removed = creds.remove(provider_id).is_some();
    if removed {
        write_credentials(paths, &creds)?;
    }
    Ok(removed)
}

type EnvLookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Key lookup and storage with a chosen keychain. [`Keys::new`] uses the process default;
/// tests pass a [`MemoryKeyStore`] (or `None`) to [`Keys::with_store`].
#[derive(Clone)]
pub struct Keys {
    paths: Paths,
    store: Option<Arc<dyn KeyStore>>,
    env: EnvLookup,
}

impl Keys {
    pub fn new(paths: &Paths) -> Self {
        Self::with_store(paths, default_store())
    }

    pub fn with_store(paths: &Paths, store: Option<Arc<dyn KeyStore>>) -> Self {
        Self {
            paths: paths.clone(),
            store,
            env: Arc::new(|k| std::env::var(k).ok()),
        }
    }

    /// Read environment variables through `env` instead of the process environment.
    pub fn with_env(
        mut self,
        env: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.env = Arc::new(env);
        self
    }

    pub fn store(&self) -> Option<&dyn KeyStore> {
        self.store.as_deref()
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// Find the key for a provider: its env var, then the keychain, then the credentials
    /// file. A keychain that fails is skipped.
    pub fn lookup(
        &self,
        provider_id: &str,
        kind: ProviderType,
        env_var: Option<&str>,
    ) -> Option<(Secret, KeySource)> {
        let var = env_var
            .map(str::to_string)
            .or_else(|| default_env_var(kind, provider_id));
        if let Some(var) = var
            && let Some(v) = (self.env)(&var)
            && !v.trim().is_empty()
        {
            return Some((Secret::new(v.trim()), KeySource::Env(var)));
        }
        if let Some(store) = &self.store {
            match store.get(provider_id) {
                Ok(Some(k)) if !k.trim().is_empty() => {
                    return Some((
                        Secret::new(k.trim()),
                        KeySource::Keychain(store.name().to_string()),
                    ));
                }
                Ok(_) => {}
                Err(e) => tracing::debug!("keychain lookup for {provider_id} failed: {e}"),
            }
        }
        let creds = read_credentials(&self.paths);
        let key = creds
            .get(provider_id)?
            .get("api_key")?
            .as_str()?
            .trim()
            .to_string();
        (!key.is_empty()).then(|| (Secret::new(key), KeySource::File))
    }

    /// Save a key in the keychain, or in the credentials file when there is no keychain
    /// or it fails. A copy left in the file from before is removed once the keychain has it.
    pub fn save(&self, provider_id: &str, key: &str) -> std::io::Result<Saved> {
        let key = key.trim();
        let mut keychain_error = None;
        if let Some(store) = &self.store {
            match store.set(provider_id, key) {
                Ok(()) => {
                    let _ = remove_from_file(&self.paths, provider_id);
                    return Ok(Saved::Keychain(store.name().to_string()));
                }
                Err(KeyStoreError::Unavailable(_)) => {}
                Err(e) => keychain_error = Some(e.to_string()),
            }
        }
        let mut creds = read_credentials(&self.paths);
        let mut t = toml::Table::new();
        t.insert("api_key".into(), toml::Value::String(key.to_string()));
        creds.insert(provider_id.to_string(), t);
        write_credentials(&self.paths, &creds)?;
        Ok(Saved::File {
            path: credentials_path(&self.paths),
            keychain_error,
        })
    }

    /// Remove a saved key from the keychain and the credentials file. Returns whether
    /// there was one.
    pub fn remove(&self, provider_id: &str) -> std::io::Result<bool> {
        let from_keychain = match &self.store {
            Some(store) => match store.delete(provider_id) {
                Ok(removed) => Ok(removed),
                Err(KeyStoreError::Unavailable(_)) => Ok(false),
                Err(e) => Err(std::io::Error::other(format!(
                    "could not remove the key from {}: {e}",
                    store.name()
                ))),
            },
            None => Ok(false),
        };
        let from_file = remove_from_file(&self.paths, provider_id)?;
        Ok(from_keychain? || from_file)
    }

    /// A named secret other than an API key (a sign-in record), from the keychain and
    /// from `credentials.toml` (as `["<name>"] value = '…'`): every copy found, keychain
    /// first. A keychain that fails is skipped.
    pub fn secret_get(&self, name: &str) -> Vec<(String, KeySource)> {
        let mut found = Vec::new();
        if let Some(store) = &self.store {
            match store.get(name) {
                Ok(Some(v)) if !v.is_empty() => {
                    found.push((v, KeySource::Keychain(store.name().to_string())));
                }
                Ok(_) => {}
                Err(e) => tracing::debug!("keychain lookup for a saved sign-in failed: {e}"),
            }
        }
        if let Some(v) = read_credentials(&self.paths)
            .get(name)
            .and_then(|t| t.get("value"))
            .and_then(toml::Value::as_str)
            .filter(|v| !v.is_empty())
        {
            found.push((v.to_string(), KeySource::File));
        }
        found
    }

    /// Save a named secret in the keychain, or in `credentials.toml` when there is no
    /// keychain or it fails. A copy left in the file is removed once the keychain has it.
    pub fn secret_set(&self, name: &str, value: &str) -> std::io::Result<Saved> {
        let mut keychain_error = None;
        if let Some(store) = &self.store {
            match store.set(name, value) {
                Ok(()) => {
                    let _ = remove_from_file(&self.paths, name);
                    return Ok(Saved::Keychain(store.name().to_string()));
                }
                Err(KeyStoreError::Unavailable(_)) => {}
                Err(e) => keychain_error = Some(e.to_string()),
            }
        }
        let mut creds = read_credentials(&self.paths);
        let mut t = toml::Table::new();
        t.insert("value".into(), toml::Value::String(value.to_string()));
        creds.insert(name.to_string(), t);
        write_credentials(&self.paths, &creds)?;
        Ok(Saved::File {
            path: credentials_path(&self.paths),
            keychain_error,
        })
    }

    /// Remove a named secret from the keychain and `credentials.toml`. Returns whether
    /// there was one.
    pub fn secret_remove(&self, name: &str) -> std::io::Result<bool> {
        self.remove(name)
    }
}

/// [`Keys::lookup`] with the process default keychain.
pub fn lookup(
    provider_id: &str,
    kind: ProviderType,
    env_var: Option<&str>,
    paths: &Paths,
) -> Option<(Secret, KeySource)> {
    Keys::new(paths).lookup(provider_id, kind, env_var)
}

/// Resolve the API key for a configured provider.
pub fn api_key(provider_id: &str, cfg: &ProviderConfig) -> Option<Secret> {
    lookup(
        provider_id,
        cfg.kind,
        cfg.api_key_env.as_deref(),
        &Paths::resolve(),
    )
    .map(|(s, _)| s)
}

/// [`Keys::save`] with the process default keychain.
pub fn store(paths: &Paths, provider_id: &str, key: &str) -> std::io::Result<Saved> {
    Keys::new(paths).save(provider_id, key)
}

/// [`Keys::remove`] with the process default keychain.
pub fn remove(paths: &Paths, provider_id: &str) -> std::io::Result<bool> {
    Keys::new(paths).remove(provider_id)
}

/// Names of environment variables that look like credentials. Child processes
/// (`bash` tool, MCP servers) get an environment with these removed.
pub fn is_secret_var(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n.ends_with("_API_KEY")
        || n.ends_with("_TOKEN")
        || n.ends_with("_SECRET")
        || n.ends_with("_PASSWORD")
        || n == "HF_TOKEN"
        || n.starts_with("AWS_SECRET")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(tag: &str) -> Paths {
        let home = std::env::temp_dir().join(format!("low-creds-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        Paths::from_env(move |k| (k == "LOW_HOME").then(|| home.clone()), None)
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn secrets_store_file_keeps_the_keychain_off() {
        let paths = paths("store");
        // No config.toml: the keychain, unless LOW_KEYCHAIN turns it off.
        assert!(keychain_on(&paths, None));
        assert!(!keychain_on(&paths, Some("off")));
        let file = paths.config_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "[secrets]\nstore = \"file\"\n").unwrap();
        assert!(
            !keychain_on(&paths, None),
            "store = file never asks the keychain"
        );
        std::fs::write(&file, "[secrets]\nstore = \"keychain\"\n").unwrap();
        assert!(keychain_on(&paths, None));
        // A config.toml that does not load leaves the keychain as it was.
        std::fs::write(&file, "[secrets\n").unwrap();
        assert!(keychain_on(&paths, None));
        let _ = std::fs::remove_dir_all(paths.config_file().parent().unwrap());
    }

    #[test]
    fn secret_var_detection() {
        assert!(is_secret_var("ANTHROPIC_API_KEY"));
        assert!(is_secret_var("github_token"));
        assert!(!is_secret_var("PATH"));
        assert!(!is_secret_var("TOKENIZERS_PARALLELISM"));
    }

    #[test]
    fn credentials_file_round_trip_and_permissions() {
        let paths = paths("file");
        let keys = Keys::with_store(&paths, None).with_env(no_env);
        let saved = keys.save("lowtest", "sk-test-123").unwrap();
        let Saved::File {
            path,
            keychain_error: None,
        } = &saved
        else {
            panic!("{saved:?}")
        };
        assert!(saved.describe().contains("credentials.toml"));
        assert!(path.is_file(), "{}", path.display());
        let (k, src) = keys
            .lookup(
                "lowtest",
                ProviderType::OpenaiCompatible,
                Some("LOW_TEST_KEY"),
            )
            .unwrap();
        assert_eq!(k.expose(), "sk-test-123");
        assert_eq!(src, KeySource::File);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(keys.remove("lowtest").unwrap());
        assert!(!keys.remove("lowtest").unwrap());
        assert!(
            keys.lookup(
                "lowtest",
                ProviderType::OpenaiCompatible,
                Some("LOW_TEST_KEY")
            )
            .is_none()
        );
        let _ = std::fs::remove_dir_all(paths.config.parent().unwrap());
    }

    #[test]
    fn keys_go_to_the_keychain_and_are_found_in_order() {
        let paths = paths("order");
        let chain = Arc::new(MemoryKeyStore::new());
        let keys = Keys::with_store(&paths, Some(chain.clone())).with_env(no_env);

        // A key saved before the keychain existed is still found, and moves on the next save.
        Keys::with_store(&paths, None)
            .save("openai", "sk-old")
            .unwrap();
        let (k, src) = keys.lookup("openai", ProviderType::Openai, None).unwrap();
        assert_eq!((k.expose(), src), ("sk-old", KeySource::File));

        let saved = keys.save("openai", "  sk-new \n").unwrap();
        assert_eq!(saved, Saved::Keychain("the test keychain".into()));
        assert_eq!(chain.saved("openai").as_deref(), Some("sk-new"));
        assert!(
            !read_credentials(&paths).contains_key("openai"),
            "the plain-text copy is gone"
        );
        let (k, src) = keys.lookup("openai", ProviderType::Openai, None).unwrap();
        assert_eq!(k.expose(), "sk-new");
        assert_eq!(src, KeySource::Keychain("the test keychain".into()));

        // The environment wins over both.
        let with_env = keys
            .clone()
            .with_env(|k| (k == "OPENAI_API_KEY").then(|| "sk-from-env".to_string()));
        let (k, src) = with_env
            .lookup("openai", ProviderType::Openai, None)
            .unwrap();
        assert_eq!(k.expose(), "sk-from-env");
        assert_eq!(src, KeySource::Env("OPENAI_API_KEY".into()));

        // Removing clears the keychain and the file.
        Keys::with_store(&paths, None)
            .save("openai", "sk-stray")
            .unwrap();
        assert!(keys.remove("openai").unwrap());
        assert!(chain.saved("openai").is_none());
        assert!(keys.lookup("openai", ProviderType::Openai, None).is_none());
        let _ = std::fs::remove_dir_all(paths.config.parent().unwrap());
    }

    #[test]
    fn a_failing_keychain_falls_back_to_the_file() {
        let paths = paths("broken");
        let keys =
            Keys::with_store(&paths, Some(Arc::new(MemoryKeyStore::broken()))).with_env(no_env);
        let saved = keys.save("anthropic", "sk-ant-1").unwrap();
        match &saved {
            Saved::File {
                keychain_error: Some(e),
                ..
            } => assert!(e.contains("locked"), "{e}"),
            other => panic!("{other:?}"),
        }
        let (k, src) = keys
            .lookup("anthropic", ProviderType::Anthropic, None)
            .unwrap();
        assert_eq!((k.expose(), src), ("sk-ant-1", KeySource::File));
        // Removing reports the keychain error, but still clears the file.
        assert!(keys.remove("anthropic").is_err());
        assert!(!read_credentials(&paths).contains_key("anthropic"));
        let _ = std::fs::remove_dir_all(paths.config.parent().unwrap());
    }

    #[test]
    fn a_missing_keychain_is_like_none() {
        let paths = paths("missing");
        let store = Arc::new(MemoryKeyStore::unavailable());
        assert!(!store.available() && MemoryKeyStore::broken().available());
        let keys = Keys::with_store(&paths, Some(store)).with_env(no_env);
        let saved = keys.save("openrouter", "sk-or-1").unwrap();
        assert!(
            matches!(
                saved,
                Saved::File {
                    keychain_error: None,
                    ..
                }
            ),
            "{saved:?}"
        );
        let (k, src) = keys
            .lookup("openrouter", ProviderType::Openrouter, None)
            .unwrap();
        assert_eq!((k.expose(), src), ("sk-or-1", KeySource::File));
        assert!(keys.remove("openrouter").unwrap());
        assert!(!keys.remove("openrouter").unwrap());
        let _ = std::fs::remove_dir_all(paths.config.parent().unwrap());
    }

    #[test]
    fn the_keychain_can_be_switched_off() {
        assert!(keychain_wanted(None));
        assert!(keychain_wanted(Some("on")));
        for off in ["off", "0", "No", "false", "file"] {
            assert!(!keychain_wanted(Some(off)), "{off}");
        }
        // Nothing in the tests has opted in, so the real keychain is never used.
        assert!(default_store().is_none());
    }
}
