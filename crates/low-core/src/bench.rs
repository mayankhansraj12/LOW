//! `low local bench` and the `bench` job: a local model's prompt-reading and generation
//! speeds, measured with llama-server's own timings for a fixed prompt (twice, the second
//! run counted), while holding the model's lease so no session's turn interleaves. The
//! speeds go to the model's `[[local.models]]` entry (`config::edit_local`), where the
//! switch price and the model pickers read them.
//!
//! Seam S2: GATE builds it. Until then nothing is measured.

use crate::config::{Config, Paths};
use low_providers::CancellationToken;
use low_types::BenchResult;

/// Measure `model` (an id in config.toml) and write its speeds to config.toml.
pub async fn run(
    _paths: &Paths,
    _cfg: &Config,
    model: &str,
    _cancel: &CancellationToken,
) -> anyhow::Result<BenchResult> {
    anyhow::bail!("this LOW cannot measure {model} yet")
}
