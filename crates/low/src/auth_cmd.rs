//! `low auth set|status|rm|login|logout`.
//!
//! API keys are saved with `set` and removed with `rm`. Sign-in providers (Sign in with
//! ChatGPT, so requests use the user's ChatGPT plan) take no key: `login` signs in in the
//! browser and `logout` revokes the tokens and forgets them.

use crate::cli::AuthCmd;
use anyhow::bail;
use low_core::auth::chatgpt::{self, LoginOptions, LoginProgress};
use low_core::auth::oauth::AuthEndpoints;
use low_core::auth::record::AccountStore;
use low_core::config::{Config, Paths, ProviderType, edit};
use low_core::secrets::{self, KeySource, Keys, Saved};
use low_core::settings;
use low_providers::CancellationToken;
use low_types::{AccountInfo, CHATGPT_USAGE_URL, SignInResult, SignInState, SignOutResult};
use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

/// The built-in sign-in provider.
pub const CHATGPT: &str = "chatgpt";

/// Read a line from the terminal without echoing it.
pub fn read_hidden(prompt: &str) -> anyhow::Result<String> {
    eprint!("{prompt}");
    std::io::stderr().flush()?;
    #[cfg(unix)]
    let restore = unsafe {
        let fd = 0;
        let mut term: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut term) == 0 {
            let old = term;
            term.c_lflag &= !libc::ECHO;
            libc::tcsetattr(fd, libc::TCSANOW, &term);
            Some(old)
        } else {
            None
        }
    };
    let mut line = String::new();
    let res = std::io::stdin().lock().read_line(&mut line);
    #[cfg(unix)]
    if let Some(old) = restore {
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &old);
        }
    }
    eprintln!();
    res?;
    Ok(line.trim().to_string())
}

/// Whether `provider` signs in instead of taking an API key.
pub fn signs_in(cfg: &Config, provider: &str) -> bool {
    settings::provider_kind(cfg, provider) == ProviderType::Chatgpt
}

/// Where a sign-in's tokens are, for messages.
fn store_name(source: &KeySource) -> String {
    match source {
        KeySource::Keychain(name) => name.clone(),
        KeySource::File => "credentials.toml".into(),
        KeySource::Env(v) => format!("${v}"),
    }
}

/// The `low auth login` that fixes `slot`.
fn login_command(slot: &str) -> String {
    format!("low auth login {slot}")
}

/// One `low auth status` row for a sign-in slot.
pub fn account_line(slot: &str, info: &AccountInfo, source: Option<&KeySource>) -> String {
    let who = info
        .label
        .clone()
        .or_else(|| info.email.clone())
        .unwrap_or_else(|| "this account".into());
    match info.state {
        SignInState::SignedIn if info.plan_usage => {
            let mut line = format!("signed in as {who} · ChatGPT plan");
            if let Some(s) = source {
                line.push_str(&format!(" · tokens in {}", store_name(s)));
            }
            line
        }
        SignInState::SignedIn => format!(
            "signed in as {who}, but plan use isn't enabled (run {} --consent)",
            login_command(slot)
        ),
        SignInState::Expired => {
            format!("sign-in expired for {who} (run {})", login_command(slot))
        }
        SignInState::SignedOut | SignInState::None => {
            format!("not signed in (run {})", login_command(slot))
        }
    }
}

/// The sign-in rows of `low auth status`: the built-in `chatgpt` always, then every
/// `[providers]` slot of that type.
pub fn account_rows(cfg: &Config, keys: &Keys) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = settings::account_status(cfg, keys)
        .into_iter()
        .map(|(id, info, source)| {
            let line = account_line(&id, &info, source.as_ref());
            (id, line)
        })
        .collect();
    if !rows.iter().any(|(id, _)| id == CHATGPT) {
        rows.insert(
            0,
            (
                CHATGPT.into(),
                account_line(CHATGPT, &AccountInfo::default(), None),
            ),
        );
    }
    rows
}

/// What `low auth login` was asked to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoginArgs {
    pub provider: String,
    /// Add another account as `chatgpt-<name>`.
    pub as_name: Option<String>,
    pub consent: bool,
    pub fresh: bool,
    /// The port to listen on for the browser (`LOW_AUTH_PORT`); `None`: the OS chooses.
    pub port: Option<u16>,
}

/// How a command talks to the user: `say` prints a line, `open` opens a page in a browser.
#[derive(Clone, Copy)]
pub struct Io<'a> {
    pub say: &'a (dyn Fn(&str) + Send + Sync),
    pub open: &'a (dyn Fn(&str) -> Result<(), String> + Send + Sync),
}

/// The slot `args` signs in to, and whether it must be added to config.toml.
fn login_slot(cfg: &Config, args: &LoginArgs) -> anyhow::Result<(String, bool)> {
    if let Some(name) = &args.as_name {
        let slot = if name == CHATGPT || name.starts_with("chatgpt-") {
            name.clone()
        } else {
            format!("chatgpt-{name}")
        };
        if slot == CHATGPT {
            return Ok((slot, false));
        }
        if let Some(pc) = cfg.providers.get(&slot) {
            if pc.kind != ProviderType::Chatgpt {
                bail!("`{slot}` is already a provider of another kind in config.toml");
            }
            return Ok((slot, false));
        }
        if let Err(e) = low_core::setup::check_provider_id(&slot) {
            bail!("{e}");
        }
        return Ok((slot, true));
    }
    let slot = if args.provider.is_empty() {
        CHATGPT.to_string()
    } else {
        args.provider.clone()
    };
    if !signs_in(cfg, &slot) {
        bail!(
            "`{slot}` does not sign in; save its API key with `low auth set {slot}` \
             (or add another ChatGPT account with `low auth login chatgpt --as <name>`)"
        );
    }
    Ok((slot, false))
}

/// `LOW_AUTH_PORT`, when set to a port number.
pub fn auth_port() -> anyhow::Result<Option<u16>> {
    match std::env::var("LOW_AUTH_PORT") {
        Ok(v) if !v.trim().is_empty() => match v.trim().parse::<u16>() {
            Ok(p) => Ok(Some(p)),
            Err(_) => bail!("LOW_AUTH_PORT must be a port number, not `{v}`"),
        },
        _ => Ok(None),
    }
}

/// Sign in to a ChatGPT slot. The page `io.open` gets is an address on this computer,
/// which holds no token.
pub async fn sign_in(
    paths: &Paths,
    cfg: &Config,
    keys: &Keys,
    ep: &AuthEndpoints,
    args: &LoginArgs,
    io: Io<'_>,
    cancel: CancellationToken,
) -> anyhow::Result<SignInResult> {
    let Io { say, open } = io;
    let (slot, add) = login_slot(cfg, args)?;
    let opts = LoginOptions {
        slot: slot.clone(),
        consent: args.consent,
        fresh: args.fresh,
        port: args.port,
        ..LoginOptions::default()
    };
    let on = |p: LoginProgress| match p {
        LoginProgress::OpenUrl(url) => {
            say("Open this page to sign in with ChatGPT:");
            say(&format!("  {url}"));
            if let Err(e) = open(&url) {
                say(&format!(
                    "(could not open a browser: {e}; open the page yourself)"
                ));
            }
            say("Finish signing in in your browser. (Ctrl+C cancels)");
        }
        LoginProgress::Exchanging | LoginProgress::Checking => {}
    };
    let done = cancel.clone();
    let result = chatgpt::login(keys, paths, ep, opts, &on, cancel).await;
    // The wait is over: from now on Ctrl+C ends the program again (see `ctrl_c`).
    done.cancel();
    let result = result.map_err(|e| anyhow::anyhow!("{}", e.user_message()))?;
    if add {
        edit::set_string(paths, Some(&format!("providers.{slot}")), "type", "chatgpt")?;
        say(&format!(
            "Added the provider `{slot}` to {}.",
            Paths::pretty(&paths.config_file())
        ));
    }
    let who = result
        .account
        .label
        .clone()
        .or_else(|| result.account.email.clone())
        .unwrap_or_else(|| "your ChatGPT account".into());
    if result.account.plan_usage {
        say(&format!("Signed in as {who}."));
    } else {
        say(&format!(
            "Signed in as {who}, but ChatGPT plan use isn't enabled for LOW. Enable it with \
             `{} --consent`, or use an API key.",
            login_command(&slot)
        ));
    }
    if let Some((_, Some(source))) = AccountStore::new(keys.clone(), paths).status(&slot) {
        say(&format!("Tokens saved in {}.", store_name(&source)));
    }
    if result.first_time {
        say(&format!(
            "You're using your ChatGPT plan. Eligible requests in LOW use it; manage usage at \
             {CHATGPT_USAGE_URL}"
        ));
    }
    if result.account.plan_usage {
        say(&format!(
            "Try it: low -m {slot}   (or pick a model with `low setup`)"
        ));
    }
    Ok(result)
}

/// Sign out of a ChatGPT slot: revoke the tokens at OpenAI, then forget them here.
pub async fn sign_out(
    paths: &Paths,
    cfg: &Config,
    keys: &Keys,
    ep: &AuthEndpoints,
    provider: &str,
    say: &(dyn Fn(&str) + Send + Sync),
) -> anyhow::Result<SignOutResult> {
    if !signs_in(cfg, provider) {
        bail!("`{provider}` does not sign in; remove its saved key with `low auth rm {provider}`");
    }
    let result = chatgpt::sign_out(keys, paths, ep, provider).await?;
    if result.revoked {
        say("Signed out of ChatGPT.");
    } else {
        say(
            "Signed out on this computer. OpenAI did not confirm it; you can disconnect LOW in \
             ChatGPT settings.",
        );
    }
    Ok(result)
}

/// Open `url` in the system browser.
pub fn open_browser(url: &str) -> Result<(), String> {
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn print_line(s: &str) {
    println!("{s}");
}

/// Cancelled on Ctrl+C, which stops a sign-in's wait for the browser. Listening for it
/// takes over Ctrl+C for the rest of the process, so once the token is cancelled (by
/// Ctrl+C, or by the sign-in when it is over) another Ctrl+C ends the program.
pub fn ctrl_c() -> CancellationToken {
    let cancel = CancellationToken::new();
    let c = cancel.clone();
    tokio::spawn(async move {
        while tokio::signal::ctrl_c().await.is_ok() {
            if c.is_cancelled() {
                std::process::exit(130);
            }
            c.cancel();
        }
    });
    cancel
}

pub async fn run(cmd: AuthCmd, paths: &Paths, cfg: &Config) -> anyhow::Result<ExitCode> {
    match cmd {
        AuthCmd::Set { provider } if signs_in(cfg, &provider) => bail!(
            "{provider} signs in; it takes no API key. Run `low auth login {provider}` instead"
        ),
        AuthCmd::Rm { provider } if signs_in(cfg, &provider) => bail!(
            "{provider} signs in; it has no saved key. Run `low auth logout {provider}` to sign out"
        ),
        AuthCmd::Set { provider } => {
            let key = if std::io::stdin().is_terminal() {
                read_hidden(&format!("API key for {provider} (input hidden): "))?
            } else {
                let mut line = String::new();
                std::io::stdin().lock().read_line(&mut line)?;
                line.trim().to_string()
            };
            if key.is_empty() {
                bail!("no key entered");
            }
            let saved = secrets::store(paths, &provider, &key)?;
            println!("saved the {provider} key to {}", saved.describe());
            if let Saved::File {
                keychain_error: Some(e),
                ..
            } = &saved
            {
                println!("note: the system keychain could not be used ({e})");
            }
            Ok(ExitCode::SUCCESS)
        }
        AuthCmd::Rm { provider } => {
            if secrets::remove(paths, &provider)? {
                println!("removed the saved {provider} key");
            } else {
                println!("no saved key for {provider}");
            }
            Ok(ExitCode::SUCCESS)
        }
        AuthCmd::Login {
            provider,
            as_name,
            consent,
            fresh,
            no_browser,
        } => {
            let args = LoginArgs {
                provider,
                as_name,
                consent,
                fresh,
                port: auth_port()?,
            };
            let no_open = |_: &str| Ok(());
            let open: &(dyn Fn(&str) -> Result<(), String> + Send + Sync) =
                if no_browser { &no_open } else { &open_browser };
            sign_in(
                paths,
                cfg,
                &Keys::new(paths),
                &AuthEndpoints::default(),
                &args,
                Io {
                    say: &print_line,
                    open,
                },
                ctrl_c(),
            )
            .await?;
            Ok(ExitCode::SUCCESS)
        }
        AuthCmd::Logout { provider } => {
            sign_out(
                paths,
                cfg,
                &Keys::new(paths),
                &AuthEndpoints::default(),
                &provider,
                &print_line,
            )
            .await?;
            Ok(ExitCode::SUCCESS)
        }
        AuthCmd::Status => {
            let mut rows: Vec<(String, ProviderType, Option<String>)> =
                ["anthropic", "openai", "openrouter"]
                    .iter()
                    .filter_map(|id| secrets::builtin_kind(id).map(|k| (id.to_string(), k, None)))
                    .collect();
            for (id, pc) in &cfg.providers {
                if matches!(
                    pc.kind,
                    ProviderType::LlamaServer | ProviderType::Ollama | ProviderType::Chatgpt
                ) {
                    continue;
                }
                rows.retain(|r| &r.0 != id);
                rows.push((id.clone(), pc.kind, pc.api_key_env.clone()));
            }
            for (id, kind, env) in rows {
                let state = match secrets::lookup(&id, kind, env.as_deref(), paths) {
                    Some((_, KeySource::Env(v))) => format!("key from ${v}"),
                    Some((_, KeySource::Keychain(name))) => format!("key from {name}"),
                    Some((_, KeySource::File)) => "key from credentials.toml".to_string(),
                    None => format!(
                        "no key (set {} or run `low auth set {id}`)",
                        env.or_else(|| secrets::default_env_var(kind, &id))
                            .unwrap_or_else(|| "an env var".into())
                    ),
                };
                println!("  {id:<14} {state}");
            }
            for (id, line) in account_rows(cfg, &Keys::new(paths)) {
                println!("  {id:<14} {line}");
            }
            let file = Paths::pretty(&paths.config.join("credentials.toml"));
            match secrets::default_store().filter(|s| s.available()) {
                Some(store) => println!(
                    "\nSaved keys and sign-ins go to {} (LOW_KEYCHAIN=off keeps them in {file} instead).",
                    store.name()
                ),
                None => println!("\nSaved keys and sign-ins go to {file} (readable only by you)."),
            }
            println!(
                "Claude needs an API key: Anthropic does not allow third-party apps to use claude.ai sign-in."
            );
            Ok(ExitCode::SUCCESS)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_core::auth::fake::{AuthorizeScript, FAKE_EMAIL, FakeOpenAi};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    /// A fresh `LOW_HOME`, with keys in its credentials file only (no keychain).
    fn home() -> (Paths, Keys) {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "low-cli-auth-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| dir.clone()), None);
        let keys = Keys::with_store(&paths, None);
        (paths, keys)
    }

    /// What a command printed, and the pages it opened.
    #[derive(Clone, Default)]
    struct Seen {
        lines: Arc<Mutex<Vec<String>>>,
        opened: Arc<Mutex<Vec<String>>>,
    }

    impl Seen {
        fn lines(&self) -> Vec<String> {
            self.lines.lock().unwrap().clone()
        }
        fn printed(&self) -> String {
            self.lines().join("\n")
        }
    }

    /// Sign in with `args`, the "browser" being the fake's, which approves (or does what
    /// it was scripted to do).
    async fn login(
        fake: &FakeOpenAi,
        paths: &Paths,
        cfg: &Config,
        keys: &Keys,
        args: LoginArgs,
    ) -> (anyhow::Result<SignInResult>, Seen) {
        let seen = Seen::default();
        let (lines, opened) = (seen.lines.clone(), seen.opened.clone());
        let say = move |s: &str| lines.lock().unwrap().push(s.to_string());
        let browser = fake.clone();
        let open = move |url: &str| {
            opened.lock().unwrap().push(url.to_string());
            let (fake, url) = (browser.clone(), url.to_string());
            tokio::spawn(async move {
                let _ = fake.browse(&url).await;
            });
            Ok(())
        };
        let r = sign_in(
            paths,
            cfg,
            keys,
            &fake.endpoints(),
            &args,
            Io {
                say: &say,
                open: &open,
            },
            CancellationToken::new(),
        )
        .await;
        (r, seen)
    }

    fn chatgpt() -> LoginArgs {
        LoginArgs {
            provider: CHATGPT.into(),
            ..LoginArgs::default()
        }
    }

    #[tokio::test]
    async fn login_status_and_logout_against_the_fake() {
        let fake = FakeOpenAi::start().await;
        let (paths, keys) = home();
        let cfg = Config::default();
        assert_eq!(
            account_rows(&cfg, &keys),
            [(
                "chatgpt".to_string(),
                "not signed in (run low auth login chatgpt)".to_string()
            )]
        );

        let (r, seen) = login(&fake, &paths, &cfg, &keys, chatgpt()).await;
        let r = r.unwrap();
        assert!(r.account.plan_usage);
        assert_eq!(r.account.email.as_deref(), Some(FAKE_EMAIL));

        // The page is opened once: an address on this computer, holding no token.
        let opened = seen.opened.lock().unwrap().clone();
        assert_eq!(opened.len(), 1);
        assert!(
            opened[0].starts_with("http://127.0.0.1:") && opened[0].contains("/auth/start?"),
            "{}",
            opened[0]
        );
        let lines = seen.lines();
        assert_eq!(lines[0], "Open this page to sign in with ChatGPT:");
        assert_eq!(lines[1], format!("  {}", opened[0]));
        let printed = seen.printed();
        assert!(
            printed.contains("Signed in as ada@example.com."),
            "{printed}"
        );
        assert!(
            printed.contains("Tokens saved in credentials.toml."),
            "{printed}"
        );
        assert!(
            printed.contains(
                "You're using your ChatGPT plan. Eligible requests in LOW use it; manage usage at https://chatgpt.com/settings/usage"
            ),
            "{printed}"
        );
        assert!(
            !printed.contains("authorize"),
            "no OpenAI address is printed"
        );

        // Nothing printed holds a token.
        let (record, _) = AccountStore::new(keys.clone(), &paths)
            .load(CHATGPT)
            .unwrap();
        for t in [
            &record.access_token,
            &record.refresh_token,
            &record.id_token,
        ]
        .into_iter()
        .flatten()
        {
            assert!(!printed.contains(t.as_str()));
        }

        assert_eq!(
            account_rows(&cfg, &keys),
            [(
                "chatgpt".to_string(),
                "signed in as ada@example.com · ChatGPT plan · tokens in credentials.toml"
                    .to_string()
            )]
        );

        // Signing in again does not say the first-time sentence again.
        let (r, seen) = login(&fake, &paths, &cfg, &keys, chatgpt()).await;
        assert!(!r.unwrap().first_time);
        assert!(!seen.printed().contains("You're using your ChatGPT plan"));

        let (record, _) = AccountStore::new(keys.clone(), &paths)
            .load(CHATGPT)
            .unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let l = lines.clone();
        let say = move |s: &str| l.lock().unwrap().push(s.to_string());
        let out = sign_out(&paths, &cfg, &keys, &fake.endpoints(), CHATGPT, &say)
            .await
            .unwrap();
        assert!(out.revoked);
        assert_eq!(*lines.lock().unwrap(), ["Signed out of ChatGPT."]);
        assert!(fake.was_revoked(record.refresh_token.as_deref().unwrap()));
        assert_eq!(
            account_rows(&cfg, &keys)[0].1,
            "not signed in (run low auth login chatgpt)"
        );
    }

    #[tokio::test]
    async fn a_signed_in_model_answers_through_the_plan_route() {
        use low_core::auth::fake::Reply;
        use low_providers::{ChatRequest, collect};
        let fake = FakeOpenAi::start().await;
        let (paths, keys) = home();
        let cfg = Config::default();
        let request = low_core::wiring::ModelRequest {
            model: Some("chatgpt".into()),
            ..Default::default()
        };
        let no_server = |_: low_types::ServerEvent| {};
        // Not signed in: no request is made, and the command to run is named.
        let e = low_core::wiring::resolve_in(
            &request,
            &cfg,
            &paths,
            &no_server,
            &keys,
            &fake.endpoints(),
        )
        .await
        .err()
        .expect("not signed in");
        assert!(format!("{e:#}").contains("low auth login chatgpt"), "{e:#}");

        login(&fake, &paths, &cfg, &keys, chatgpt())
            .await
            .0
            .unwrap();
        let target = low_core::wiring::resolve_in(
            &request,
            &cfg,
            &paths,
            &no_server,
            &keys,
            &fake.endpoints(),
        )
        .await
        .unwrap();
        assert_eq!(target.kind, low_types::ProviderKind::OpenAiResponses);
        assert_eq!(
            target.label, "chatgpt/gpt-6.2-sol",
            "the first listed model"
        );
        let req = ChatRequest::simple(
            target.model.clone(),
            vec![low_types::Message::user_text("Say exactly: Hello, world!")],
        );
        let stream = target
            .provider
            .stream(req.clone(), CancellationToken::new())
            .await
            .unwrap();
        let (msg, ..) = collect(stream).await.unwrap();
        assert_eq!(msg.text(), "Hello, world!");
        let sent = fake.requests_to("/v1/responses");
        let body: serde_json::Value = serde_json::from_str(&sent[0].body).unwrap();
        assert_eq!(body["store"], false);
        assert_eq!(body["stream"], true);
        assert!(sent[0].bearer().is_some());

        // The plan's usage limit ends the turn with the notice, not a retry.
        fake.push_response(Reply::api_error(
            429,
            "subscription_sharing_usage_limit_exceeded",
            None,
        ));
        let e = target
            .provider
            .stream(req, CancellationToken::new())
            .await
            .err()
            .unwrap();
        assert!(!e.retryable());
        assert!(e.to_string().starts_with(
            "Usage limit reached. Review your plan or app limit in ChatGPT settings: https://chatgpt.com/settings/usage"
        ));
    }

    #[tokio::test]
    async fn a_declined_sign_in_changes_nothing() {
        let fake = FakeOpenAi::start().await;
        fake.set_authorize(AuthorizeScript::Deny);
        let (paths, keys) = home();
        let (r, _) = login(&fake, &paths, &Config::default(), &keys, chatgpt()).await;
        assert_eq!(
            r.unwrap_err().to_string(),
            "You declined to connect LOW to your ChatGPT plan. Nothing was changed."
        );
        assert_eq!(
            account_rows(&Config::default(), &keys)[0].1,
            "not signed in (run low auth login chatgpt)"
        );
    }

    #[tokio::test]
    async fn without_plan_use_the_sign_in_is_kept_and_consent_is_offered() {
        let fake = FakeOpenAi::start().await;
        fake.grant_plan(false);
        let (paths, keys) = home();
        let cfg = Config::default();
        let (r, seen) = login(&fake, &paths, &cfg, &keys, chatgpt()).await;
        assert!(!r.unwrap().account.plan_usage);
        let printed = seen.printed();
        assert!(
            printed.contains(
                "Signed in as ada@example.com, but ChatGPT plan use isn't enabled for LOW. \
                 Enable it with `low auth login chatgpt --consent`, or use an API key."
            ),
            "{printed}"
        );
        assert!(!printed.contains("You're using your ChatGPT plan"));
        assert_eq!(
            account_rows(&cfg, &keys)[0].1,
            "signed in as ada@example.com, but plan use isn't enabled (run low auth login chatgpt --consent)"
        );

        // `--consent` asks again; this time plan use is allowed.
        fake.grant_plan(true);
        let args = LoginArgs {
            consent: true,
            ..chatgpt()
        };
        let (r, _) = login(&fake, &paths, &cfg, &keys, args).await;
        assert!(r.unwrap().account.plan_usage);
        let authorize = fake.requests_to("/api/accounts/authorize");
        assert_eq!(
            authorize.last().unwrap().query("prompt"),
            Some("consent"),
            "the consent page is asked for"
        );
    }

    #[tokio::test]
    async fn another_account_gets_its_own_provider() {
        let fake = FakeOpenAi::start().await;
        let (paths, keys) = home();
        fake.sign_in_as("user-work", "ada@work.example");
        let args = LoginArgs {
            as_name: Some("work".into()),
            ..chatgpt()
        };
        let (r, seen) = login(&fake, &paths, &Config::default(), &keys, args).await;
        let r = r.unwrap();
        assert_eq!(r.provider, "chatgpt-work");
        assert!(seen.printed().contains("Added the provider `chatgpt-work`"));
        assert!(seen.printed().contains("Try it: low -m chatgpt-work"));
        let cfg = low_core::config::load_user(&paths).unwrap();
        assert_eq!(cfg.providers["chatgpt-work"].kind, ProviderType::Chatgpt);
        let rows = account_rows(&cfg, &keys);
        assert_eq!(rows[0].1, "not signed in (run low auth login chatgpt)");
        assert_eq!(rows[1].0, "chatgpt-work");
        assert!(
            rows[1]
                .1
                .starts_with("signed in as ada@work.example (chatgpt-work) · ChatGPT plan"),
            "{rows:?}"
        );
    }

    #[tokio::test]
    async fn an_unconfirmed_sign_out_still_signs_out_here() {
        let fake = FakeOpenAi::start().await;
        let (paths, keys) = home();
        let cfg = Config::default();
        login(&fake, &paths, &cfg, &keys, chatgpt())
            .await
            .0
            .unwrap();
        fake.revoke_answers(Some(503));
        let lines = Arc::new(Mutex::new(Vec::new()));
        let l = lines.clone();
        let say = move |s: &str| l.lock().unwrap().push(s.to_string());
        let out = sign_out(&paths, &cfg, &keys, &fake.endpoints(), CHATGPT, &say)
            .await
            .unwrap();
        assert!(!out.revoked);
        assert_eq!(
            *lines.lock().unwrap(),
            [
                "Signed out on this computer. OpenAI did not confirm it; you can disconnect LOW in ChatGPT settings."
            ]
        );
        assert_eq!(
            account_rows(&cfg, &keys)[0].1,
            "not signed in (run low auth login chatgpt)"
        );
    }

    #[tokio::test]
    async fn keys_commands_refuse_sign_in_providers() {
        let (paths, _) = home();
        let cfg = Config::default();
        let e = run(
            AuthCmd::Set {
                provider: "chatgpt".into(),
            },
            &paths,
            &cfg,
        )
        .await
        .unwrap_err();
        assert!(e.to_string().contains("`low auth login chatgpt`"), "{e}");
        let e = run(
            AuthCmd::Rm {
                provider: "chatgpt".into(),
            },
            &paths,
            &cfg,
        )
        .await
        .unwrap_err();
        assert!(e.to_string().contains("`low auth logout chatgpt`"), "{e}");
        let args = LoginArgs {
            provider: "anthropic".into(),
            ..LoginArgs::default()
        };
        let e = login_slot(&cfg, &args).unwrap_err();
        assert!(e.to_string().contains("low auth set anthropic"), "{e}");
    }

    #[test]
    fn each_sign_in_state_has_its_status_line() {
        let info = |state, plan_usage| AccountInfo {
            state,
            label: Some("ada@example.com".into()),
            email: Some("ada@example.com".into()),
            plan_usage,
        };
        let keychain = KeySource::Keychain("the macOS Keychain".into());
        assert_eq!(
            account_line(
                "chatgpt",
                &info(SignInState::SignedIn, true),
                Some(&keychain)
            ),
            "signed in as ada@example.com · ChatGPT plan · tokens in the macOS Keychain"
        );
        assert_eq!(
            account_line("chatgpt", &info(SignInState::Expired, false), None),
            "sign-in expired for ada@example.com (run low auth login chatgpt)"
        );
        assert_eq!(
            account_line("chatgpt-work", &info(SignInState::SignedOut, false), None),
            "not signed in (run low auth login chatgpt-work)"
        );
        assert_eq!(
            account_line("chatgpt", &info(SignInState::SignedIn, false), None),
            "signed in as ada@example.com, but plan use isn't enabled (run low auth login chatgpt --consent)"
        );
    }
}
