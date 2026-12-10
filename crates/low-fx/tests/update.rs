//! Updating LOW from the terminal's settings area against a real host in a temporary home:
//! "Update" starts the host's update job, which ends at once with nothing found (no check
//! ran, nothing reaches the network), and "Restart now" with nothing ready says why
//! instead of quitting.

mod support;

use low_view::app::settings::{SettingsEffect, SettingsJob, SettingsOutcome};
use low_view::app::{Effect, Outcome};
use support::{Home, start};

#[tokio::test(flavor = "multi_thread")]
async fn update_starts_the_job_and_restart_needs_a_ready_update() {
    let home = Home::new("update");
    let (fx, sunk) = start(home.host_config(), None);

    let o = fx.run(Effect::Settings(SettingsEffect::StartUpdate));
    let Some(Outcome::Settings(SettingsOutcome::JobStarted {
        id,
        job: SettingsJob::Update,
    })) = o
    else {
        panic!("the update job: {o:?}");
    };
    let (ok, message, _) = sunk.finished(id);
    assert!(!ok, "nothing was found to update to: {message}");
    assert!(!message.is_empty());

    let o = fx.run(Effect::Settings(SettingsEffect::Restart));
    match o {
        Some(Outcome::Settings(SettingsOutcome::JobFailed {
            job: SettingsJob::Update,
            error,
        })) => assert!(error.contains("no update is ready"), "{error}"),
        other => panic!("a restart with nothing ready fails: {other:?}"),
    }
}
