//! Edits of `[[local.models]]` entries in config.toml, in place, keeping comments and
//! layout: the speeds `low local bench` measured.
//!
//! Seam S2: GATE writes them. Until then nothing is written.

use super::{ConfigError, Paths};

/// Set `read_tps` and `gen_tps` (tokens a second) of the `[[local.models]]` entry whose
/// `id` is `model`.
pub fn set_speeds(
    paths: &Paths,
    model: &str,
    _read_tps: f32,
    _gen_tps: f32,
) -> Result<(), ConfigError> {
    Err(ConfigError::Parse {
        path: paths.config_file().display().to_string(),
        message: format!("the speeds of {model} cannot be written yet"),
    })
}
