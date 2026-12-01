//! The effects the seam brought across, against a real host in a temporary home.

use low_core::config::Paths;
use low_core::host::{Host, HostConfig};
use low_fx::Executor;
use low_view::app::settings::{Scope, SettingsEffect, SettingsJob, SettingsOutcome};
use low_view::app::{AppAction, Effect, Outcome, TerminalEffect, TerminalOutcome};
use serde_json::json;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

fn home(tag: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("low-fx-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    home
}

fn executor(home: &std::path::Path) -> (Executor, mpsc::Receiver<AppAction>) {
    let h = home.to_path_buf();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    let (host, _events) = Host::start(HostConfig::new(paths));
    let (tx, rx) = mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let fx = Executor::new(host, tokio::runtime::Handle::current(), move |a| {
        let _ = tx.lock().unwrap().send(a);
    });
    (fx, rx)
}

/// The next outcome the sink gets.
fn next(rx: &mpsc::Receiver<AppAction>) -> Outcome {
    loop {
        match rx
            .recv_timeout(Duration::from_secs(10))
            .expect("an outcome")
        {
            AppAction::Done(o) => return o,
            _ => continue,
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_load_and_write_through_the_host() {
    let home = home("settings");
    let project = home.join("api");
    std::fs::create_dir_all(&project).unwrap();
    let (fx, rx) = executor(&home);
    let fx = fx.with_project(Some(project.clone()), vec![]);

    assert!(fx.run(Effect::Settings(SettingsEffect::Load)).is_none());
    let Outcome::Settings(SettingsOutcome::Loaded(l)) = next(&rx) else {
        panic!("a load answers Loaded");
    };
    assert_eq!(l.error, None);
    assert_eq!(l.layers.folder.as_deref(), Some(project.to_str().unwrap()));
    assert_eq!(l.layers.defaults["context"]["warn_pct"], json!(70));

    fx.run(Effect::Settings(SettingsEffect::Set {
        key: "context.warn_pct".into(),
        value: json!(60),
    }));
    let o = next(&rx);
    assert!(
        matches!(&o, Outcome::Settings(SettingsOutcome::Saved { key, result: Ok(()), .. }) if key == "context.warn_pct"),
        "{o:?}"
    );
    assert_eq!(
        fx.host().config().context.warn_pct,
        60,
        "the host read it again"
    );

    fx.run(Effect::Settings(SettingsEffect::SetIn {
        scope: Scope::ProjectLocal,
        key: "context.warn_pct".into(),
        value: json!(50),
    }));
    let Outcome::Settings(SettingsOutcome::SavedIn {
        result: Ok(layers), ..
    }) = next(&rx)
    else {
        panic!("a scoped write answers SavedIn");
    };
    assert_eq!(layers.project[0].values["context"]["warn_pct"], json!(50));
    assert!(project.join(".low/settings.local.toml").is_file());

    fx.run(Effect::Settings(SettingsEffect::SetIn {
        scope: Scope::Project,
        key: "context.warn_pct".into(),
        value: json!(40),
    }));
    let o = next(&rx);
    assert!(
        matches!(
            o,
            Outcome::Settings(SettingsOutcome::SavedIn { result: Err(_), .. })
        ),
        "the shared file is never written"
    );
    assert!(!project.join(".low/settings.toml").exists());

    fx.run(Effect::Terminal(TerminalEffect::Acks));
    assert!(matches!(
        next(&rx),
        Outcome::Terminal(TerminalOutcome::Acks(0))
    ));
    fx.run(Effect::Terminal(TerminalEffect::MemoryFiles(
        project.clone(),
    )));
    let Outcome::Terminal(TerminalOutcome::MemoryFiles(files)) = next(&rx) else {
        panic!("memory files");
    };
    assert!(files.iter().all(|f| f.tokens.is_none()), "{files:?}");

    // What is not brought across yet says so.
    let o = fx.run(Effect::Settings(SettingsEffect::TestKey(
        "anthropic".into(),
    )));
    assert!(
        matches!(
            o,
            Some(Outcome::Settings(SettingsOutcome::JobFailed { job: SettingsJob::KeyTest(ref p), ref error }))
                if p == "anthropic" && error == low_fx::NOT_BUILT
        ),
        "{o:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}
