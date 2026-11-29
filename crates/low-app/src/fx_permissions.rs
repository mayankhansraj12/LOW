//! Allow everything's effects (seam S1; lane EGUI owns it from here): the host's
//! `permissions` calls, off the UI thread.

use low_core::host::Host;
use low_view::app::Outcome;
use low_view::app::permissions::{PermissionsEffect, PermissionsOutcome};

/// The outcome of one of Allow everything's effects (run on the runtime).
pub async fn run(host: Host, e: PermissionsEffect) -> Outcome {
    let o = match e {
        PermissionsEffect::Info { project } => PermissionsOutcome::Info {
            result: host.allow_all_info(&project).map_err(|e| e.to_string()),
            project,
        },
        PermissionsEffect::Ack { project } => PermissionsOutcome::Acked {
            result: host.ack_allow_all(&project).map_err(|e| e.to_string()),
            project,
        },
        PermissionsEffect::Forget => {
            PermissionsOutcome::Forgot(host.forget_acks().map_err(|e| e.to_string()))
        }
    };
    Outcome::Permissions(o)
}
