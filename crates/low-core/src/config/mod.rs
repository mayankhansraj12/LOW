//! Configuration: file locations, schema and loading.

pub mod edit;
pub mod edit_local;
pub mod paths;
pub mod project;
pub mod schema;

pub use paths::Paths;
pub use schema::*;

use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("invalid config in {path}: {message}")]
    Parse { path: String, message: String },
}

/// Load the user config. A missing file yields defaults.
pub fn load_user(paths: &Paths) -> Result<Config, ConfigError> {
    load_file(&paths.config_file())
}

pub fn load_file(path: &Path) -> Result<Config, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text, path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(ConfigError::Io {
            path: path.display().to_string(),
            source: e,
        }),
    }
}

pub fn parse(text: &str, path: &Path) -> Result<Config, ConfigError> {
    let mut cfg: Config = toml::from_str(text).map_err(|e| ConfigError::Parse {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    expand_home(&mut cfg);
    Ok(cfg)
}

/// A local model's files and llama-server may be written from the home folder, as
/// `~/models/x.gguf`: they are read as the full path.
fn expand_home(cfg: &mut Config) {
    let expand = |p: &mut std::path::PathBuf| *p = paths::expand_home(p);
    if let Some(b) = cfg.local.server_binary.as_mut() {
        expand(b);
    }
    for m in &mut cfg.local.models {
        expand(&mut m.path);
        m.binary.as_mut().map(expand);
        m.mmproj.as_mut().map(expand);
    }
}
