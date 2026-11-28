//! "Check for updates": one request to LOW's releases page, only when the user clicks.
//! Nothing checks on its own (`[app] check_updates = "never"`), and nothing is downloaded.
//!
//! This is the seam: LOW has no releases address yet, so a check says so.

use low_types::UpdateInfo;

/// The releases API (`<api>/latest`), once the repository is public.
pub const RELEASES_API: Option<&str> = None;

/// Why a check found nothing.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    /// LOW has no releases address yet.
    #[error("LOW has no public address yet")]
    NoAddress,
    /// The request failed.
    #[error("{0}")]
    Http(String),
    /// The answer was not a release.
    #[error("{0}")]
    Format(String),
}

/// This LOW's version.
pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Ask `api` for the latest release.
pub async fn check(
    _client: &reqwest::Client,
    _api: Option<&str>,
) -> Result<UpdateInfo, UpdateError> {
    Err(UpdateError::NoAddress)
}
