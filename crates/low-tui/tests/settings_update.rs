//! Updating LOW from the settings area: About's "Check for updates" row through each phase
//! of an update as the screen draws it at 80 × 24, its keys (Enter by phase, `x`, `o`,
//! `c`), and the restart the screen hands to its embedder.

mod support;

use low_tui::settings::{AppHost, Reply, Request, Screen, Target};
use low_types::{AppEvent, InstallKind, InstallUpdate, JobEvent, JobId, UpdateInfo};
use low_view::app::settings::{
    Facts, Loaded, SettingsAction, SettingsEffect, SettingsJob, SettingsOutcome, UpdatePhase,
};
use low_view::app::terminal::{Page, SessionFacts};
use low_view::app::{AppAction, Effect, Outcome, UiAction};
use low_view::keymap::{Keymap, Platform};
use std::path::PathBuf;
use support::{FakeHost, frame, key};

const PAGE: &str = "https://example.invalid/releases/v0.3.0";

/// About, its "Check for updates" row selected, after a check that found 0.3.0, which LOW
/// updates itself.
fn about(host: &FakeHost) -> Screen {
    let session = SessionFacts {
        title: "Fix flaky parser test".into(),
        model: "anthropic/claude-opus-5-5".into(),
        ..SessionFacts::default()
    };
    let mut s = Screen::new(Keymap::new(Platform::Other), Some(session));
    s.set_env(Default::default());
    s.set_cwd(Some(PathBuf::from("/work/api")));
    s.open(Target::Row("about.updates".into()), host);
    assert_eq!(
        s.page(),
        Page::Section(low_view::app::settings::Section::About)
    );
    let loaded = Loaded {
        facts: Facts {
            version: "0.2.0".into(),
            releases: true,
            ..Facts::default()
        },
        ..Loaded::default()
    };
    done(&mut s, host, SettingsOutcome::Loaded(Box::new(loaded)));
    let info = UpdateInfo {
        current: "0.2.0".into(),
        latest: Some("0.3.0".into()),
        url: Some(PAGE.into()),
        install: Some(InstallUpdate::Own {
            kind: InstallKind::Archive,
            asks_password: false,
        }),
    };
    done(&mut s, host, SettingsOutcome::Updates(Ok(info)));
    s
}

fn done(s: &mut Screen, host: &dyn AppHost, o: SettingsOutcome) {
    s.on_app(AppAction::Done(Outcome::Settings(o)), host);
}

fn job(s: &mut Screen, host: &dyn AppHost, event: JobEvent) {
    s.on_app(
        AppAction::Host(AppEvent::Job {
            id: JobId(7),
            event,
        }),
        host,
    );
}

fn started(s: &mut Screen, host: &dyn AppHost) {
    done(
        s,
        host,
        SettingsOutcome::JobStarted {
            id: JobId(7),
            job: SettingsJob::Update,
        },
    );
}

fn ran(host: &FakeHost, e: &Effect) -> bool {
    host.effects.lock().unwrap().contains(e)
}

fn ready(command: Option<&str>) -> JobEvent {
    let mut data = serde_json::json!({"version": "0.3.0"});
    if let Some(c) = command {
        data["command"] = c.into();
    }
    JobEvent::Finished {
        ok: true,
        message: String::new(),
        data: Some(data),
    }
}

#[test]
fn about_updates_downloads_and_restarts() {
    let host = FakeHost::new();
    let mut s = about(&host);
    let f = frame(&mut s, 80, 24);
    assert!(f.contains("LOW 0.3.0 is available."), "{f}");
    assert!(f.contains("Update"), "{f}");

    // `o`: What's new.
    assert_eq!(
        s.on_key(key("o"), &host),
        Reply::Ask(Request::Open(PAGE.into()))
    );

    // Enter: Update.
    s.on_key(key("enter"), &host);
    assert!(ran(&host, &Effect::Settings(SettingsEffect::StartUpdate)));
    started(&mut s, &host);
    job(
        &mut s,
        &host,
        JobEvent::Progress {
            done: 12_400_000,
            total: 41_000_000,
            note: "download".into(),
            rate: None,
        },
    );
    let f = frame(&mut s, 80, 24);
    assert!(f.contains("Downloading LOW 0.3.0…"), "{f}");
    assert!(f.contains("12.4 MB of 41.0 MB"), "{f}");
    assert!(f.contains("30 %"), "the bar: {f}");

    // A ready update with nothing working: the screen hands the restart to its embedder.
    assert_eq!(s.take_restart(), None);
    job(&mut s, &host, ready(None));
    assert_eq!(s.take_restart(), Some(false));
    assert_eq!(s.take_restart(), None, "once");
    let f = frame(&mut s, 80, 24);
    assert!(
        f.contains("LOW 0.3.0 is ready. Restart LOW to finish."),
        "{f}"
    );
    assert!(f.contains("Restart now"), "{f}");
    assert!(s.follows_update(), "kept when it closes");

    // The embedder declined; Enter is "Restart now", which the embedder does not decline.
    s.on_key(key("enter"), &host);
    assert_eq!(s.take_restart(), Some(true));
    assert!(s.restart(&host), "the fake host takes it");
    assert!(ran(&host, &Effect::Settings(SettingsEffect::Restart)));
}

#[test]
fn x_cancels_the_download() {
    let host = FakeHost::new();
    let mut s = about(&host);
    s.on_key(key("enter"), &host);
    started(&mut s, &host);
    s.on_key(key("x"), &host);
    assert!(ran(&host, &Effect::CancelJob(JobId(7))));
    let f = frame(&mut s, 80, 24);
    assert!(f.contains("LOW 0.3.0 is available."), "{f}");
    assert!(!s.follows_update());
}

#[test]
fn a_command_to_run_is_copied_with_c() {
    let host = FakeHost::new();
    let mut s = about(&host);
    s.on_key(key("enter"), &host);
    started(&mut s, &host);
    let cmd = "sudo apt install ./low_0.3.0_amd64.deb";
    job(&mut s, &host, ready(Some(cmd)));
    assert_eq!(s.take_restart(), None, "LOW does not put it in place");
    let f = frame(&mut s, 80, 24);
    assert!(
        f.contains("LOW 0.3.0 is downloaded. To install it, run:"),
        "{f}"
    );
    assert!(f.contains(cmd), "{f}");
    assert_eq!(
        s.on_key(key("c"), &host),
        Reply::Ask(Request::Copy(cmd.into()))
    );
}

#[test]
fn a_restart_the_host_refuses_says_why() {
    /// A host whose `restart_after_update` fails.
    struct Refuses(FakeHost);
    impl AppHost for Refuses {
        fn run(&self, effect: Effect) -> Option<Outcome> {
            if effect == Effect::Settings(SettingsEffect::Restart) {
                return Some(Outcome::Settings(SettingsOutcome::JobFailed {
                    job: SettingsJob::Update,
                    error: "no update is ready".into(),
                }));
            }
            self.0.run(effect)
        }
        fn project(&self) -> Option<low_types::ProjectId> {
            None
        }
    }
    let host = Refuses(FakeHost::new());
    let mut s = about(&host.0);
    s.on_app(
        AppAction::Ui(UiAction::Settings(SettingsAction::StartUpdate)),
        &host,
    );
    started(&mut s, &host);
    job(&mut s, &host, ready(None));
    s.on_app(
        AppAction::Ui(UiAction::Settings(SettingsAction::RestartToUpdate)),
        &host,
    );
    assert_eq!(s.take_restart(), Some(true));
    assert!(!s.restart(&host));
    assert_eq!(
        s.model().settings.update,
        UpdatePhase::Failed("no update is ready".into())
    );
    let f = frame(&mut s, 80, 24);
    assert!(f.contains("Could not update: no update is ready"), "{f}");
}

#[test]
fn a_new_screen_takes_over_the_update() {
    let host = FakeHost::new();
    let mut old = about(&host);
    old.on_key(key("enter"), &host);
    started(&mut old, &host);
    let mut new = about(&host);
    new.carry_update(&old);
    assert!(matches!(
        new.model().settings.update,
        UpdatePhase::Running { job: JobId(7), .. }
    ));
    job(&mut new, &host, ready(None));
    assert_eq!(new.take_restart(), Some(false), "its job's events reach it");
}
