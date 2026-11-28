//! Permissions › Sandbox, "Check again": the sandbox's probes, off the UI thread.

use low_core::host::Host;
use low_view::app::Outcome;
use low_view::app::settings::SettingsOutcome;

/// Run the probes again; `AppEvent::Sandbox` tells the other windows.
pub async fn check(host: Host) -> Outcome {
    Outcome::Settings(SettingsOutcome::Sandbox(host.sandbox_check().await))
}
