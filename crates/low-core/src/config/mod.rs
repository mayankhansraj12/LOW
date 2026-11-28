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
    toml::from_str(text).map_err(|e| ConfigError::Parse {
        path: path.display().to_string(),
        message: e.to_string(),
    })
}
