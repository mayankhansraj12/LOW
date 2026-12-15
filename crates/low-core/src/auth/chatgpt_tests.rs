//! Signing in, renewing and signing out against [`crate::auth::fake::FakeOpenAi`].

use super::*;
use crate::auth::fake::{AuthorizeScript, FAKE_EMAIL, FAKE_SUBJECT, FakeOpenAi, Recorded, Reply};
use crate::secrets::{KeySource, MemoryKeyStore};
use low_types::SignInState;
use std::path::PathBuf;
use std::sync::Mutex as StdMutex;
use tokio::sync::mpsc;

struct Env {
    dir: PathBuf,
    paths: Paths,
    keys: Keys,
    fake: FakeOpenAi,
    ep: AuthEndpoints,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn env(tag: &str) -> Env {
    let dir = std::env::temp_dir().join(format!("low-signin-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let h = dir.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    let keys = Keys::with_store(&paths, Some(Arc::new(MemoryKeyStore::new())));
    let fake = FakeOpenAi::start().await;
    let ep = fake.endpoints();
    Env {
        dir,
        paths,
        keys,
        fake,
        ep,
    }
}

impl Env {
    fn store(&self) -> AccountStore {
        AccountStore::new(self.keys.clone(), &self.paths)
    }

    fn record(&self, slot: &str) -> AccountRecord {
        self.store().load(slot).expect("a saved record").0
    }

    fn auth(&self, slot: &str) -> Arc<ChatGptAuth> {
        ChatGptAuth::new(slot, self.keys.clone(), &self.paths, self.ep.clone())
    }

    /// Sign in to `slot`, the "browser" opening the page once it is reported.
    async fn sign_in_with(
        &self,
        opts: LoginOptions,
    ) -> Result<low_types::SignInResult, LoginError> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let on = move |p: LoginProgress| {
            if let LoginProgress::OpenUrl(u) = p {
                let _ = tx.send(u);
            }
        };
        let browser = async {
            if let Some(url) = rx.recv().await {
                let _ = self.fake.browse(&url).await;
            }
        };
        let (r, ()) = tokio::join!(
            login(
                &self.keys,
                &self.paths,
                &self.ep,
                opts,
                &on,
                CancellationToken::new()
            ),
            browser
        );
        r
    }

    async fn sign_in(&self, slot: &str) -> Result<low_types::SignInResult, LoginError> {
        self.sign_in_with(opts(slot)).await
    }

    /// The query of the last authorize request.
    fn last_authorize(&self) -> Recorded {
        self.fake
            .requests_to("/api/accounts/authorize")
            .pop()
            .expect("an authorize request")
    }
}

fn opts(slot: &str) -> LoginOptions {
    LoginOptions {
        slot: slot.into(),
        timeout: Duration::from_secs(10),
        ..LoginOptions::default()
    }
}

#[tokio::test]
async fn a_first_sign_in_registers_and_a_later_one_reuses_the_registration() {
    let e = env("first").await;
    let r = e.sign_in("chatgpt").await.unwrap();
    assert!(r.first_time, "say once that the plan is in use");
    assert_eq!(r.provider, "chatgpt");
    assert_eq!(
        r.account,
        low_types::AccountInfo {
            state: SignInState::SignedIn,
            label: Some(FAKE_EMAIL.into()),
            email: Some(FAKE_EMAIL.into()),
            plan_usage: true,
        }
    );
    let host_id = std::fs::read_to_string(host_id::path(&e.paths))
        .unwrap()
        .trim()
        .to_string();
    let a = e.last_authorize();
    assert_eq!(a.query("client_id"), Some(REGISTRATION_CLIENT_ID));
    assert_eq!(a.query("agent_name_hint"), Some("LOW"));
    assert_eq!(a.query("ext_agent_host_id"), Some(host_id.as_str()));
    assert_eq!(a.query("id_token_hint"), None);
    assert_eq!(a.query("login_hint"), None);
    let redirect = a.query("redirect_uri").unwrap().to_string();
    assert!(redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/auth/callback"));
    let issued = e.fake.issued_clients();
    assert_eq!(issued.len(), 1);
    let exchange = &e.fake.requests_to("/api/accounts/oauth/token")[0];
    assert_eq!(exchange.field("client_id").as_ref(), Some(&issued[0]));
    assert_eq!(exchange.field("redirect_uri"), Some(redirect));
    assert_eq!(
        exchange.field("resource").as_deref(),
        Some(RESOURCE_FOR_TESTS)
    );
    assert!(exchange.field("client_secret").is_none());

    let saved = e.record("chatgpt");
    assert_eq!(saved.client_id, issued[0]);
    assert_eq!(saved.subject.as_deref(), Some(FAKE_SUBJECT));
    assert_eq!(saved.host_id, host_id);
    assert!(saved.plan_scope() && saved.welcomed);
    let first_id_token = saved.id_token.clone().unwrap();

    // Signing in again: the same client, the hints, no agent name, no new registration.
    let r = e.sign_in("chatgpt").await.unwrap();
    assert!(!r.first_time);
    let a = e.last_authorize();
    assert_eq!(a.query("client_id"), Some(issued[0].as_str()));
    assert_eq!(a.query("agent_name_hint"), None);
    assert_eq!(a.query("id_token_hint"), Some(first_id_token.as_str()));
    assert_eq!(a.query("login_hint"), Some(FAKE_EMAIL));
    assert_eq!(a.query("ext_agent_host_id"), Some(host_id.as_str()));
    assert_eq!(e.fake.issued_clients(), issued);
    assert_ne!(e.record("chatgpt").access_token, saved.access_token);
}

const RESOURCE_FOR_TESTS: &str = "https://api.openai.com/v1";

#[tokio::test]
async fn declining_or_an_unfinished_registration_saves_nothing() {
    let e = env("declined").await;
    e.fake.set_authorize(AuthorizeScript::Deny);
    let err = e.sign_in("chatgpt").await.unwrap_err();
    assert!(matches!(err, LoginError::Denied), "{err:?}");
    assert_eq!(
        err.user_message(),
        "You declined to connect LOW to your ChatGPT plan. Nothing was changed."
    );
    assert!(e.store().load("chatgpt").is_none());
    assert!(e.fake.requests_to("/api/accounts/oauth/token").is_empty());

    e.fake.set_authorize(AuthorizeScript::OmitClient);
    let err = e.sign_in("chatgpt").await.unwrap_err();
    assert!(matches!(err, LoginError::RegistrationIncomplete), "{err:?}");
    assert!(e.store().load("chatgpt").is_none());
    assert!(e.fake.requests_to("/api/accounts/oauth/token").is_empty());
}

#[tokio::test]
async fn a_wrong_state_is_ignored_and_the_wait_goes_on() {
    let e = env("state").await;
    e.fake.set_authorize(AuthorizeScript::WrongState);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let on = move |p: LoginProgress| {
        if let LoginProgress::OpenUrl(u) = p {
            let _ = tx.send(u);
        }
    };
    let browser = async {
        let url = rx.recv().await.unwrap();
        let (status, _) = e.fake.browse(&url).await.unwrap();
        assert_eq!(status, 400, "the stale answer is refused");
        e.fake.set_authorize(AuthorizeScript::Approve);
        let (status, _) = e.fake.browse(&url).await.unwrap();
        assert_eq!(status, 200, "opening the page again works");
    };
    let (r, ()) = tokio::join!(
        login(
            &e.keys,
            &e.paths,
            &e.ep,
            opts("chatgpt"),
            &on,
            CancellationToken::new()
        ),
        browser
    );
    assert!(r.is_ok(), "{r:?}");
}

#[tokio::test]
async fn another_client_or_account_leaves_the_saved_one_alone() {
    let e = env("other").await;
    e.sign_in("chatgpt").await.unwrap();
    let before = e.record("chatgpt");

    e.fake.set_authorize(AuthorizeScript::OtherClient);
    let err = e.sign_in("chatgpt").await.unwrap_err();
    assert!(matches!(err, LoginError::ClientMismatch), "{err:?}");
    assert_eq!(e.record("chatgpt").refresh_token, before.refresh_token);

    e.fake.set_authorize(AuthorizeScript::Approve);
    e.fake.sign_in_as("user-bob", "bob@example.com");
    let err = e.sign_in("chatgpt").await.unwrap_err();
    match &err {
        LoginError::IdentityMismatch { expected, got } => {
            assert_eq!(
                (expected.as_str(), got.as_str()),
                (FAKE_EMAIL, "bob@example.com")
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(err.user_message().contains("--as <name>"));
    let after = e.record("chatgpt");
    assert_eq!(after.subject, before.subject);
    assert_eq!(after.refresh_token, before.refresh_token);
    assert_eq!(
        e.fake.requests_to("/api/accounts/oauth/revoke").len(),
        1,
        "the other account's new session is revoked"
    );
}

#[tokio::test]
async fn a_failed_exchange_keeps_the_issued_client_for_the_next_attempt() {
    let e = env("grant").await;
    e.fake.fail_token(Reply::oauth_error(400, "invalid_grant"));
    let err = e.sign_in("chatgpt").await.unwrap_err();
    assert_eq!(
        err.user_message(),
        "The sign-in could not be completed. Try again."
    );
    let pending = e.record("chatgpt");
    let issued = e.fake.issued_clients();
    assert_eq!(vec![pending.client_id.clone()], issued);
    assert!(pending.subject.is_none() && !pending.has_tokens());
    assert_eq!(pending.info("chatgpt").state, SignInState::None);

    e.sign_in("chatgpt").await.unwrap();
    let a = e.last_authorize();
    assert_eq!(a.query("client_id"), Some(issued[0].as_str()));
    assert_eq!(a.query("agent_name_hint"), None);
    assert_eq!(e.fake.issued_clients(), issued, "not registered again");
}

#[tokio::test]
async fn without_the_plan_scope_the_sign_in_stays_but_is_not_used() {
    let e = env("noplan").await;
    e.fake.grant_plan(false);
    let r = e.sign_in("chatgpt").await.unwrap();
    assert!(!r.account.plan_usage && !r.first_time);
    assert_eq!(r.account.state, SignInState::SignedIn);
    let err = e.auth("chatgpt").token().await.unwrap_err();
    assert!(err.to_string().contains("isn't enabled"), "{err}");
    assert!(err.to_string().contains("--consent"), "{err}");
    assert!(e.fake.requests_to("/v1/responses").is_empty());

    // Enabling it later: the consent page again, with the whole scope set.
    e.fake.grant_plan(true);
    let r = e
        .sign_in_with(LoginOptions {
            consent: true,
            ..opts("chatgpt")
        })
        .await
        .unwrap();
    assert!(r.account.plan_usage && r.first_time);
    let a = e.last_authorize();
    assert_eq!(a.query("prompt"), Some("consent"));
    assert!(a.query("scope").unwrap().contains(PLAN_SCOPE));
    assert!(e.auth("chatgpt").token().await.is_ok());
}

#[tokio::test]
async fn a_renewal_rotates_and_is_saved_before_use() {
    let e = env("rotate").await;
    e.fake.set_access_lifetime(100); // inside the renewal margin
    e.sign_in("chatgpt").await.unwrap();
    let before = e.record("chatgpt");
    let auth = e.auth("chatgpt");
    let token = auth.token().await.unwrap();
    assert_eq!(e.fake.refresh_calls(), 1);
    let after = e.record("chatgpt");
    assert_eq!(after.access_token.as_deref(), Some(token.expose()));
    assert_ne!(after.refresh_token, before.refresh_token);
    assert!(
        !e.fake
            .refresh_is_live(before.refresh_token.as_deref().unwrap())
    );
    assert!(
        e.fake
            .refresh_is_live(after.refresh_token.as_deref().unwrap())
    );
    assert_eq!(after.id_token, before.id_token, "the ID token is kept");
    let refresh = e
        .fake
        .requests_to("/api/accounts/oauth/token")
        .into_iter()
        .find(|r| r.field("grant_type").as_deref() == Some("refresh_token"))
        .unwrap();
    assert_eq!(refresh.field("client_id"), Some(before.client_id.clone()));
    assert_eq!(refresh.field("scope"), None);
    // The next renewal uses the replacement.
    auth.token().await.unwrap();
    assert_eq!(e.fake.refresh_calls(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_tasks_and_two_stores_renew_once() {
    let e = env("race").await;
    e.fake.set_access_lifetime(100);
    e.sign_in("chatgpt").await.unwrap();
    e.fake.set_access_lifetime(3600);
    let (a, b) = (e.auth("chatgpt"), e.auth("chatgpt"));
    let (x, y, z) = tokio::join!(a.token(), b.token(), a.token());
    let (x, y, z) = (x.unwrap(), y.unwrap(), z.unwrap());
    assert_eq!(e.fake.refresh_calls(), 1);
    assert!(x == y && y == z);
    // A token is not renewed again before it needs to be.
    a.token().await.unwrap();
    assert_eq!(e.fake.refresh_calls(), 1);
}

#[tokio::test]
async fn earliest_refresh_at_holds_a_renewal_back_until_expiry() {
    let e = env("earliest").await;
    e.fake.set_access_lifetime(100);
    e.fake.set_earliest_refresh_in(Some(50));
    e.sign_in("chatgpt").await.unwrap();
    e.auth("chatgpt").token().await.unwrap();
    assert_eq!(e.fake.refresh_calls(), 0);
}

#[tokio::test]
async fn a_revoked_or_expired_session_clears_tokens_and_keeps_the_mapping() {
    for (tag, reply) in [
        ("revoked", None),
        (
            "expired",
            Some(Reply::nested_error(400, "refresh_token_expired")),
        ),
    ] {
        let e = env(tag).await;
        e.fake.set_access_lifetime(100);
        e.sign_in("chatgpt").await.unwrap();
        let before = e.record("chatgpt");
        match reply {
            None => e.fake.revoke_all(),
            Some(r) => e.fake.fail_refresh(r),
        }
        let err = e.auth("chatgpt").token().await.unwrap_err();
        assert!(
            matches!(err, AuthError::SignInRequired(_)),
            "{tag}: {err:?}"
        );
        assert!(
            err.to_string().contains("expired or was disconnected"),
            "{err}"
        );
        let after = e.record("chatgpt");
        assert!(after.access_token.is_none() && after.refresh_token.is_none());
        assert_eq!(after.id_token, before.id_token, "kept for id_token_hint");
        assert_eq!(after.client_id, before.client_id);
        assert_eq!(after.subject, before.subject);
        assert_eq!(after.email, before.email);
        assert_eq!(after.info("chatgpt").state, SignInState::Expired);
        // Still nothing to use, without asking OpenAI again.
        assert!(e.auth("chatgpt").token().await.is_err());
        assert_eq!(e.fake.refresh_calls(), 1, "{tag}");
        // Signing in again uses the same registration.
        e.sign_in("chatgpt").await.unwrap();
        assert_eq!(e.fake.issued_clients().len(), 1);
    }
}

#[tokio::test]
async fn an_unreachable_renewal_keeps_everything() {
    let e = env("unreach").await;
    e.fake.set_access_lifetime(200); // due for renewal, still valid
    e.sign_in("chatgpt").await.unwrap();
    let before = e.record("chatgpt");
    e.fake
        .fail_refresh(Reply::oauth_error(503, "temporarily_unavailable"));
    let token = e.auth("chatgpt").token().await.unwrap();
    assert_eq!(Some(token.expose()), before.access_token.as_deref());
    assert_eq!(e.record("chatgpt").refresh_token, before.refresh_token);

    // Once the token has expired, the error says it may be retried.
    let e = env("unreach2").await;
    e.fake.set_access_lifetime(0);
    e.sign_in("chatgpt").await.unwrap();
    let before = e.record("chatgpt");
    e.fake
        .fail_refresh(Reply::new(502, "text/html", "<html>bad gateway</html>"));
    let err = e.auth("chatgpt").token().await.unwrap_err();
    assert!(matches!(err, AuthError::Temporary(_)), "{err:?}");
    assert_eq!(e.record("chatgpt").refresh_token, before.refresh_token);

    // A client OpenAI no longer knows: kept, and the way out named.
    e.fake
        .fail_refresh(Reply::oauth_error(401, "invalid_client"));
    let err = e.auth("chatgpt").token().await.unwrap_err();
    assert!(err.to_string().contains("--new"), "{err}");
    assert_eq!(e.record("chatgpt").refresh_token, before.refresh_token);
}

#[tokio::test]
async fn a_refused_token_is_renewed_once() {
    let e = env("rejected").await;
    e.sign_in("chatgpt").await.unwrap();
    let auth = e.auth("chatgpt");
    let old = auth.token().await.unwrap();
    assert_eq!(e.fake.refresh_calls(), 0);
    e.fake.expire_access_tokens();
    let new = auth.rejected(&old).await.unwrap();
    assert_ne!(new, old);
    assert_eq!(e.fake.refresh_calls(), 1);
    // Another task that saw the same refusal gets the new one without renewing again.
    assert_eq!(auth.rejected(&old).await.unwrap(), new);
    assert_eq!(e.fake.refresh_calls(), 1);
}

#[tokio::test]
async fn the_model_list_is_the_plans_in_its_order() {
    let e = env("models").await;
    let auth = e.auth("chatgpt");
    let err = models(&auth, &e.ep).await.unwrap_err();
    assert!(err.contains("low auth login chatgpt"), "{err}");
    e.sign_in("chatgpt").await.unwrap();
    let list = models(&auth, &e.ep).await.unwrap();
    let got: Vec<(&str, Option<&str>)> = list
        .iter()
        .map(|m| (m.id.as_str(), m.name.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            ("gpt-6.2-sol", Some("GPT-6.2 Sol")),
            ("gpt-6.1-sol", Some("GPT-6.1 Sol"))
        ]
    );
    // Each model's efforts are kept with the list: what it names, or nothing.
    use low_types::ReasoningLevel::*;
    let efforts = |m| efforts(&e.paths, "chatgpt", m).map(|x| x.levels());
    assert_eq!(
        efforts("gpt-6.2-sol"),
        Some(vec![Off, Low, Medium, High, XHigh])
    );
    assert_eq!(efforts("gpt-6.1-sol"), None);
    assert_eq!(efforts_in(&serde_json::json!({}), "gpt-6.2-sol"), None);
    // A 401 renews the token once and asks again.
    e.fake.expire_access_tokens();
    assert_eq!(models(&auth, &e.ep).await.unwrap().len(), 2);
    assert_eq!(e.fake.refresh_calls(), 1);
    let bearer = e.fake.requests_to("/v1/models").pop().unwrap();
    assert_eq!(bearer.bearer(), e.record("chatgpt").access_token.as_deref());
}

#[tokio::test]
async fn signing_out_revokes_clears_and_keeps_the_registration() {
    let e = env("signout").await;
    e.sign_in("chatgpt").await.unwrap();
    let before = e.record("chatgpt");
    let host = std::fs::read_to_string(host_id::path(&e.paths)).unwrap();
    let out = sign_out(&e.keys, &e.paths, &e.ep, "chatgpt").await.unwrap();
    assert!(out.revoked);
    assert_eq!(out.account.state, SignInState::SignedOut);
    assert_eq!(out.account.label.as_deref(), Some(FAKE_EMAIL));
    assert!(!out.account.plan_usage);
    let rt = before.refresh_token.as_deref().unwrap();
    assert!(e.fake.was_revoked(rt));
    let revoke = e
        .fake
        .requests_to("/api/accounts/oauth/revoke")
        .pop()
        .unwrap();
    assert_eq!(revoke.field("token").as_deref(), Some(rt));
    assert_eq!(
        revoke.field("token_type_hint").as_deref(),
        Some("refresh_token")
    );
    assert_eq!(revoke.field("client_id"), Some(before.client_id.clone()));
    let after = e.record("chatgpt");
    assert!(after.access_token.is_none() && after.refresh_token.is_none());
    assert!(after.id_token.is_none());
    assert_eq!(after.client_id, before.client_id);
    assert_eq!(after.subject, before.subject);
    assert_eq!(
        std::fs::read_to_string(host_id::path(&e.paths)).unwrap(),
        host
    );
    let (info, source) = e.store().status("chatgpt").unwrap();
    assert_eq!((info.state, source), (SignInState::SignedOut, None));
    assert!(e.auth("chatgpt").token().await.is_err());

    // The next sign-in reuses the registration, with the email but no ID token to hint.
    e.sign_in("chatgpt").await.unwrap();
    let a = e.last_authorize();
    assert_eq!(a.query("client_id"), Some(before.client_id.as_str()));
    assert_eq!(a.query("id_token_hint"), None);
    assert_eq!(a.query("login_hint"), Some(FAKE_EMAIL));
}

#[tokio::test]
async fn an_unconfirmed_sign_out_still_clears_the_tokens() {
    let e = env("unconfirmed").await;
    e.sign_in("chatgpt").await.unwrap();
    e.fake.revoke_answers(Some(503));
    let out = sign_out(&e.keys, &e.paths, &e.ep, "chatgpt").await.unwrap();
    assert!(!out.revoked);
    assert_eq!(
        e.fake.requests_to("/api/accounts/oauth/revoke").len(),
        4,
        "3 retries"
    );
    assert!(!e.record("chatgpt").has_tokens());
    // Nothing to sign out of: nothing to revoke either.
    let out = sign_out(&e.keys, &e.paths, &e.ep, "nobody").await.unwrap();
    assert_eq!(out.account.state, SignInState::None);
}

#[tokio::test]
async fn slots_are_separate_accounts() {
    let e = env("slots").await;
    e.sign_in("chatgpt").await.unwrap();
    e.fake.sign_in_as("user-work", "ada@work.example");
    let r = e.sign_in("chatgpt-work").await.unwrap();
    assert_eq!(
        r.account.label.as_deref(),
        Some("ada@work.example (chatgpt-work)")
    );
    assert_eq!(e.fake.issued_clients().len(), 2, "one registration each");
    assert_ne!(
        e.record("chatgpt").client_id,
        e.record("chatgpt-work").client_id
    );
    sign_out(&e.keys, &e.paths, &e.ep, "chatgpt-work")
        .await
        .unwrap();
    assert!(
        e.record("chatgpt").has_tokens(),
        "the other slot is untouched"
    );
}

#[tokio::test]
async fn cancelling_a_sign_in_frees_the_port() {
    let e = env("cancel").await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let on = move |p: LoginProgress| {
        if let LoginProgress::OpenUrl(u) = p {
            let _ = tx.send(u);
        }
    };
    let cancel = CancellationToken::new();
    let c = cancel.clone();
    let stop = async {
        let url = rx.recv().await.unwrap();
        c.cancel();
        url
    };
    let (r, url) = tokio::join!(
        login(&e.keys, &e.paths, &e.ep, opts("chatgpt"), &on, cancel),
        stop
    );
    assert!(matches!(r, Err(LoginError::Cancelled)), "{r:?}");
    assert!(
        e.fake.browse(&url).await.is_err(),
        "nobody listens any more"
    );
}

/// Collects every log line `low_core` and `low_providers` write.
#[derive(Clone, Default)]
struct Capture(Arc<StdMutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// The whole life of a sign-in, with every log line and error checked for secrets.
#[tokio::test]
async fn end_to_end_no_token_reaches_a_log_or_an_error() {
    // The process-wide subscriber, so the sign-in tests running beside this one are
    // checked too (a per-thread one misses lines when callsites are shared).
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter("low_core::auth=trace,low_core::jobs=trace,low_providers=trace")
        .with_writer(capture.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::set_global_default(subscriber).expect("only this test sets one");

    let e = env("e2e").await;
    let mut shown = Vec::new();
    // First registration, then a later sign-in.
    shown.push(format!("{:?}", e.sign_in("chatgpt").await.unwrap()));
    e.fake.set_access_lifetime(100);
    shown.push(format!("{:?}", e.sign_in("chatgpt").await.unwrap()));
    // A renewal, the models, a refused token.
    let auth = e.auth("chatgpt");
    let t = auth.token().await.unwrap();
    shown.push(format!("{t:?} {t}"));
    shown.push(format!("{:?}", models(&auth, &e.ep).await.unwrap()));
    e.fake.expire_access_tokens();
    shown.push(format!("{:?}", auth.rejected(&t).await));
    // Revoked, then an expired refresh token.
    e.fake.revoke_all();
    shown.push(auth.token().await.unwrap_err().to_string());
    e.sign_in("chatgpt").await.unwrap();
    e.fake
        .fail_refresh(Reply::oauth_error(400, "refresh_token_expired"));
    shown.push(format!("{:?}", auth.token().await.unwrap_err()));
    // Errors along the way.
    e.fake.fail_token(Reply::oauth_error(400, "invalid_grant"));
    let err = e.sign_in("chatgpt").await.unwrap_err();
    shown.push(format!("{err:?} {err}"));
    e.fake.sign_in_as("user-bob", "bob@example.com");
    let err = e.sign_in("chatgpt").await.unwrap_err();
    shown.push(format!("{err:?} {err}"));
    // Signing out.
    e.fake.sign_in_as(FAKE_SUBJECT, FAKE_EMAIL);
    e.sign_in("chatgpt").await.unwrap();
    shown.push(format!("{:?}", e.record("chatgpt")));
    let out = sign_out(&e.keys, &e.paths, &e.ep, "chatgpt").await.unwrap();
    assert!(out.revoked);
    shown.push(format!("{out:?}"));
    shown.push(format!("{:?}", e.store().status("chatgpt")));

    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(
        logs.contains("signed in to ChatGPT"),
        "the capture works: {logs}"
    );
    let everything = format!("{logs}\n{}", shown.join("\n"));
    for needle in [
        "at-fake-",
        "rt-fake-",
        "code-",
        "eyJ",
        "code_verifier",
        "/authorize",
        "id_token_hint",
    ] {
        assert!(
            !everything.contains(needle),
            "`{needle}` was written:\n{everything}"
        );
    }
    assert_eq!(
        e.store().status("chatgpt").unwrap().1,
        None::<KeySource>,
        "no tokens after signing out"
    );
}
