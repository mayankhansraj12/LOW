//! The first step of a `low-app` an update opened again (`LOW_RESTARTED_FROM=<pid>`,
//! `low_core::update::wait_for_restart`, which `native::main` calls before anything else
//! runs): it waits for the old app to exit, so that the old one does not take this start
//! over `fx_ipc::forward`, and forgets the variable. One test alone in its own program,
//! as it changes the environment. Run with `cargo test -p low-app --test restart`.

#[cfg(unix)]
#[test]
fn a_restarted_app_waits_for_the_old_one_to_exit() {
    use std::time::{Duration, Instant};
    let mut old = std::process::Command::new("sleep")
        .arg("1")
        .spawn()
        .expect("sleep runs");
    let pid = old.id();
    // Reaped as soon as it exits, so it is gone rather than a zombie.
    let reaper = std::thread::spawn(move || old.wait());
    // SAFETY: the only test of this program; the reaper reads no environment.
    unsafe { std::env::set_var("LOW_RESTARTED_FROM", pid.to_string()) };
    let started = Instant::now();
    low_core::update::wait_for_restart();
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(700), "waited {waited:?}");
    assert!(waited < Duration::from_secs(10), "waited {waited:?}");
    assert!(std::env::var_os("LOW_RESTARTED_FROM").is_none());
    reaper.join().unwrap().unwrap();

    // Started the usual way: nothing to wait for.
    let started = Instant::now();
    low_core::update::wait_for_restart();
    assert!(started.elapsed() < Duration::from_millis(500));
}
