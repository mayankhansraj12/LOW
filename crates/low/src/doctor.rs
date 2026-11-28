//! `low doctor`: what LOW can see on this machine ([`low_core::diagnostics::report`], the
//! same text the apps' "Copy diagnostics" copies).

use low_core::config::{Config, Paths};
use std::process::ExitCode;

pub async fn run(paths: &Paths, cfg: &Config) -> anyhow::Result<ExitCode> {
    print!("{}", low_core::diagnostics::report(paths, cfg).await);
    Ok(ExitCode::SUCCESS)
}
