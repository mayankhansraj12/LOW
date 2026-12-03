//! Where LOW keeps its files.
//!
//! macOS and Linux use XDG-style paths on purpose (one layout to document);
//! Windows uses `%APPDATA%` / `%LOCALAPPDATA%`. `LOW_HOME` overrides everything.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// `config.toml`, `themes/`, `commands/`, global `LOW.md`.
    pub config: PathBuf,
    /// `models/`, `presets.d/`.
    pub data: PathBuf,
    /// `sessions/`, `logs/`, `servers/`, `trust.toml`.
    pub state: PathBuf,
    /// Discovery and calibration caches.
    pub cache: PathBuf,
}

impl Paths {
    pub fn resolve() -> Self {
        Self::from_env(
            |k| std::env::var_os(k).map(PathBuf::from),
            std::env::home_dir(),
        )
    }

    /// Testable resolver: `env` looks up a variable, `home` is the user's home.
    pub fn from_env(env: impl Fn(&str) -> Option<PathBuf>, home: Option<PathBuf>) -> Self {
        if let Some(root) = env("LOW_HOME").filter(|p| !p.as_os_str().is_empty()) {
            return Self {
                config: root.join("config"),
                data: root.join("data"),
                state: root.join("state"),
                cache: root.join("cache"),
            };
        }
        let home = home.unwrap_or_else(|| PathBuf::from("."));
        if cfg!(windows) {
            let roaming = env("APPDATA").unwrap_or_else(|| home.join("AppData").join("Roaming"));
            let local = env("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local"));
            return Self {
                config: roaming.join("low"),
                data: local.join("low").join("data"),
                state: local.join("low").join("state"),
                cache: local.join("low").join("cache"),
            };
        }
        let xdg = |var: &str, fallback: &[&str]| {
            env(var)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| fallback.iter().fold(home.clone(), |p, seg| p.join(seg)))
        };
        Self {
            config: xdg("XDG_CONFIG_HOME", &[".config"]).join("low"),
            data: xdg("XDG_DATA_HOME", &[".local", "share"]).join("low"),
            state: xdg("XDG_STATE_HOME", &[".local", "state"]).join("low"),
            cache: xdg("XDG_CACHE_HOME", &[".cache"]).join("low"),
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config.join("config.toml")
    }
    pub fn themes_dir(&self) -> PathBuf {
        self.config.join("themes")
    }
    pub fn commands_dir(&self) -> PathBuf {
        self.config.join("commands")
    }
    pub fn global_memory(&self) -> PathBuf {
        self.config.join("LOW.md")
    }
    pub fn models_dir(&self) -> PathBuf {
        self.data.join("models")
    }
    pub fn sessions_dir(&self) -> PathBuf {
        self.state.join("sessions")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.state.join("logs")
    }
    pub fn servers_dir(&self) -> PathBuf {
        self.state.join("servers")
    }
    /// The usage history: the monthly ledgers, their rollups, the price journal and a
    /// fetched price table.
    pub fn usage_dir(&self) -> PathBuf {
        self.state.join("usage")
    }
    /// The attached files' store (plan-attachments 4.3): `blobs/`, `forms/`, `tmp/`.
    pub fn files_dir(&self) -> PathBuf {
        self.state.join("files")
    }
    /// Links to stored files under their own names, for Quick Look and "Open".
    pub fn preview_dir(&self) -> PathBuf {
        self.cache.join("preview")
    }
    pub fn trust_file(&self) -> PathBuf {
        self.state.join("trust.toml")
    }
    /// The projects where "Allow everything" was confirmed (`crate::acks`).
    pub fn acks_file(&self) -> PathBuf {
        self.state.join("acks.toml")
    }
    /// Where a running app listens for `low app` and `/app` (Unix; Windows uses the
    /// named pipe `\\.\pipe\low-app-<user>` instead).
    pub fn app_socket(&self) -> PathBuf {
        self.state.join("app.sock")
    }
    pub fn calibration_file(&self) -> PathBuf {
        self.cache.join("calibration.json")
    }

    /// Show a path with `~` for the home directory (for display only); the home directory
    /// itself is `~`. The rest keeps the system's separator: `~/.config/low` here,
    /// `~\AppData\Roaming` on Windows.
    pub fn pretty(path: &Path) -> String {
        if let Some(home) = std::env::home_dir()
            && let Ok(rest) = path.strip_prefix(&home)
        {
            if rest.as_os_str().is_empty() {
                return "~".to_string();
            }
            return format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display());
        }
        path.display().to_string()
    }
}

/// `path` with a leading `~` (alone, or followed by a separator) read as the home folder;
/// any other path, and `~name`, as it is.
pub fn expand_home(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), std::env::home_dir()) {
        (Ok(rest), Some(home)) => {
            if rest.as_os_str().is_empty() {
                home
            } else {
                home.join(rest)
            }
        }
        _ => path.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn resolve(vars: &[(&str, &str)]) -> Paths {
        let map: HashMap<String, PathBuf> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), PathBuf::from(v)))
            .collect();
        Paths::from_env(|k| map.get(k).cloned(), Some(PathBuf::from("/home/u")))
    }

    #[test]
    fn a_leading_tilde_is_the_home_folder() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(expand_home(Path::new("~")), home);
        assert_eq!(
            expand_home(Path::new("~/models/m.gguf")),
            home.join("models").join("m.gguf")
        );
        for kept in ["models/m.gguf", "~bob/m.gguf", "a/~/m.gguf"] {
            assert_eq!(expand_home(Path::new(kept)), PathBuf::from(kept));
        }
        let cfg = crate::config::parse(
            "[local]\nserver_binary = \"~/bin/llama-server\"\n\n[[local.models]]\nid = \"m\"\n\
             path = \"~/models/m.gguf\"\nmmproj = \"~/models/p.gguf\"\n",
            Path::new("config.toml"),
        )
        .unwrap();
        assert_eq!(
            cfg.local.server_binary,
            Some(home.join("bin").join("llama-server"))
        );
        assert_eq!(cfg.local.models[0].path, home.join("models").join("m.gguf"));
        assert_eq!(
            cfg.local.models[0].mmproj,
            Some(home.join("models").join("p.gguf"))
        );
    }

    #[test]
    fn a_path_in_the_home_folder_is_shown_with_a_tilde_and_one_separator() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(Paths::pretty(&home), "~");
        let file = home.join("low").join("config.toml");
        let want = if cfg!(windows) {
            r"~\low\config.toml"
        } else {
            "~/low/config.toml"
        };
        assert_eq!(Paths::pretty(&file), want);
        let elsewhere = home.parent().unwrap_or(&home).join("other");
        if elsewhere.strip_prefix(&home).is_err() {
            assert_eq!(Paths::pretty(&elsewhere), elsewhere.display().to_string());
        }
    }

    #[test]
    fn low_home_overrides_everything() {
        let p = resolve(&[("LOW_HOME", "/tmp/lowhome"), ("XDG_CONFIG_HOME", "/x")]);
        assert_eq!(p.config, PathBuf::from("/tmp/lowhome/config"));
        assert_eq!(p.state, PathBuf::from("/tmp/lowhome/state"));
        assert_eq!(p.acks_file(), PathBuf::from("/tmp/lowhome/state/acks.toml"));
    }

    #[cfg(not(windows))]
    #[test]
    fn xdg_defaults_and_overrides() {
        let p = resolve(&[]);
        assert_eq!(p.config, PathBuf::from("/home/u/.config/low"));
        assert_eq!(p.data, PathBuf::from("/home/u/.local/share/low"));
        assert_eq!(p.state, PathBuf::from("/home/u/.local/state/low"));
        assert_eq!(p.cache, PathBuf::from("/home/u/.cache/low"));
        let p = resolve(&[
            ("XDG_STATE_HOME", "/var/st"),
            ("XDG_CACHE_HOME", "relative"),
        ]);
        assert_eq!(p.state, PathBuf::from("/var/st/low"));
        // Relative XDG values are ignored per the spec.
        assert_eq!(p.cache, PathBuf::from("/home/u/.cache/low"));
    }
}
