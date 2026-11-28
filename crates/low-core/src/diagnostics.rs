//! "Copy diagnostics" (ui-spec.md 6.4, Advanced): what `low doctor` prints, as text the
//! apps can copy.
//!
//! Seam S3: only the version line so far. DATA moves the body of `low doctor` here, and
//! `low doctor` prints this report.

use crate::config::{Config, Paths};

/// The report `low doctor` prints: the version, the system, the paths, llama.cpp and the
/// local models, the providers and the sign-ins. It may run llama-server and ask each
/// configured server for its models, so call it off the UI thread.
pub async fn report(paths: &Paths, cfg: &Config) -> String {
    let _ = (paths, cfg);
    format!("low {}\n", env!("CARGO_PKG_VERSION"))
}
