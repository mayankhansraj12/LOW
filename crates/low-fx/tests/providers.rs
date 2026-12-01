//! Settings › Providers and Keybindings against a real host: a key saved, tested and
//! removed (never in an outcome or an event), a server's models listed and some hidden,
//! a server added, a ChatGPT sign-in started and cancelled, and a shortcut saved. The
//! provider is a fake server on 127.0.0.1.

mod support;

use low_core::auth::oauth::AuthEndpoints;
use low_view::app::settings::{KeyFrom, SettingsEffect as E, SettingsJob, SettingsOutcome as O};
use low_view::app::{ApiKey, Effect, Outcome};
use serde_json::json;
use support::{Fake, Home, start};

const SECRET: &str = "sk-fx-secret-0001";

fn settings(o: Outcome) -> O {
    match o {
        Outcome::Settings(s) => s,
        other => panic!("a settings outcome, not {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_is_saved_tested_and_removed_and_a_servers_models_listed() {
    let home = Home::new("providers");
    let fake = Fake::start(&[(
        "/v1/models",
        r#"{"data":[{"id":"qwen-coder"},{"id":"tiny"}]}"#,
    )]);
    home.config(&format!(
        "[providers.work]\ntype = \"openai-compatible\"\nbase_url = \"{}/v1\"\n",
        fake.url
    ));
    let (fx, sunk) = start(home.host_config(), None);

    // Save: in the credentials file (no keychain here).
    fx.run(Effect::Settings(E::SaveKey {
        provider: "work".into(),
        key: ApiKey::new(format!("  {SECRET} ")),
    }));
    let o = settings(sunk.outcome());
    assert!(
        matches!(&o, O::KeySaved { provider, result: Ok(()) } if provider == "work"),
        "{o:?}"
    );
    fx.run(Effect::Settings(E::LoadKeys));
    let O::Keys(rows) = settings(sunk.outcome()) else {
        panic!("the keys");
    };
    let work = rows
        .iter()
        .find(|r| r.provider == "work")
        .expect("work's row");
    assert_eq!(work.from, KeyFrom::File);

    // Test: a job, which sends the key to the server and nowhere else.
    assert!(
        fx.run(Effect::Settings(E::TestKey("work".into())))
            .is_none()
    );
    let O::JobStarted {
        id,
        job: SettingsJob::KeyTest(p),
    } = settings(sunk.outcome())
    else {
        panic!("a key test starts a job");
    };
    assert_eq!(p, "work");
    let (ok, message, _) = sunk.finished(id);
    assert!(ok, "{message}");
    let sent = fake.got.lock().unwrap().clone();
    assert!(
        sent.iter().any(|g| g.line.starts_with("GET /v1/models")
            && g.headers.get("authorization").map(String::as_str)
                == Some(&format!("Bearer {SECRET}"))),
        "{sent:?}"
    );

    // The server's models, at once a job.
    let o = fx.run(Effect::Settings(E::ListModels("work".into())));
    let Some(Outcome::Settings(O::JobStarted {
        id,
        job: SettingsJob::ServerList(_),
    })) = o
    else {
        panic!("a list answers its job at once: {o:?}");
    };
    let (ok, message, data) = sunk.finished(id);
    assert!(ok, "{message}");
    assert!(data.unwrap().to_string().contains("qwen-coder"));

    // Hide one: a plain write of the provider's `hide`.
    fx.run(Effect::Settings(E::Set {
        key: "providers.work.hide".into(),
        value: json!(["tiny"]),
    }));
    let o = settings(sunk.outcome());
    assert!(matches!(o, O::Saved { result: Ok(()), .. }), "{o:?}");
    assert!(home.read_config().contains("hide = [\"tiny\"]"));
    assert_eq!(
        fx.host().config().providers["work"].hide,
        vec!["tiny".to_string()]
    );

    // Remove.
    fx.run(Effect::Settings(E::RemoveKey("work".into())));
    let o = settings(sunk.outcome());
    assert!(matches!(o, O::KeyRemoved { result: Ok(()), .. }), "{o:?}");
    fx.run(Effect::Settings(E::LoadKeys));
    let O::Keys(rows) = settings(sunk.outcome()) else {
        panic!("the keys");
    };
    assert_eq!(
        rows.iter().find(|r| r.provider == "work").unwrap().from,
        KeyFrom::Missing
    );

    // A test with no key says so.
    fx.run(Effect::Settings(E::TestKey("work".into())));
    let o = settings(sunk.outcome());
    assert!(matches!(o, O::JobFailed { .. }), "{o:?}");

    // The key was in no outcome and no event.
    let seen = sunk.seen.lock().unwrap();
    assert!(seen.iter().all(|a| !a.contains(SECRET)), "the key leaked");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_is_added_with_its_key() {
    let home = Home::new("server");
    let (fx, sunk) = start(home.host_config(), None);
    fx.run(Effect::Settings(E::SaveServer {
        name: "lab".into(),
        address: "http://127.0.0.1:9/v1".into(),
        key: Some(ApiKey::new(SECRET)),
        new: true,
    }));
    let o = settings(sunk.outcome());
    let O::ServerSaved {
        name,
        result: Ok(config),
    } = o
    else {
        panic!("saved: {o:?}");
    };
    assert_eq!(name, "lab");
    assert_eq!(
        config["providers"]["lab"]["base_url"],
        json!("http://127.0.0.1:9/v1")
    );
    assert!(home.read_config().contains("[providers.lab]"));
    assert!(!home.read_config().contains(SECRET), "never in config.toml");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chatgpt_sign_in_starts_and_is_cancelled() {
    let home = Home::new("signin");
    // Nothing answers the sign-in's pages here: the job waits for the browser.
    let fake = Fake::start(&[]);
    let mut cfg = home.host_config();
    cfg.endpoints.chatgpt = AuthEndpoints::all_at(&fake.url);
    let (fx, sunk) = start(cfg, None);
    let o = fx.run(Effect::Settings(E::SignIn {
        provider: "chatgpt".into(),
        consent: false,
        fresh: false,
    }));
    let Some(Outcome::Settings(O::JobStarted {
        id,
        job: SettingsJob::SignIn(p),
    })) = o
    else {
        panic!("a sign-in answers its job at once: {o:?}");
    };
    assert_eq!(p, "chatgpt");
    fx.run(Effect::CancelJob(id));
    let (ok, _, _) = sunk.finished(id);
    assert!(!ok, "a cancelled sign-in does not sign in");
    fx.run(Effect::Settings(E::LoadAccounts));
    let O::Accounts(rows) = settings(sunk.outcome()) else {
        panic!("the accounts");
    };
    assert!(rows.iter().all(|r| r.stored.is_none()), "{rows:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shortcut_is_saved_and_an_unknown_action_refused() {
    let home = Home::new("keys");
    let (fx, sunk) = start(home.host_config(), None);
    fx.run(Effect::Settings(E::SetKeys {
        action: "app.palette".into(),
        chords: Some(vec!["ctrl+shift+p".into()]),
    }));
    let o = settings(sunk.outcome());
    assert!(
        matches!(&o, O::Saved { key, result: Ok(()), .. } if key == "keys"),
        "{o:?}"
    );
    assert!(home.read_config().contains("ctrl+shift+p"));

    fx.run(Effect::Settings(E::SetKeys {
        action: "app.nothing".into(),
        chords: None,
    }));
    let o = settings(sunk.outcome());
    assert!(
        matches!(&o, O::Saved { result: Err(e), .. } if e == "No action is named app.nothing."),
        "{o:?}"
    );
}
