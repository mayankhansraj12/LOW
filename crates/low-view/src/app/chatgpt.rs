//! Sign in with ChatGPT in the app: the words OpenAI's guidelines ask for, and the state of
//! a sign-in that runs in the browser. Onboarding's cloud path and Settings › Providers
//! both use them.
//!
//! A sign-in is a host job ([`JobSpec::SignIn`]). It reports one page to open (an address
//! on this computer that forwards to OpenAI; it holds no token), which the app opens in
//! the system browser once, then finishes with the account. No token ever reaches the app.

use low_types::{AccountInfo, JobId, JobSpec, SignInState};

/// The provider id of the built-in ChatGPT slot.
pub const CHATGPT: &str = "chatgpt";

/// The button that starts a sign-in (text only until the approved logo is in).
pub const CONTINUE: &str = "Continue with ChatGPT";
/// The card that offers it.
pub const CARD_TITLE: &str = "Use your ChatGPT plan";
pub const CARD_BODY: &str = "Complete eligible AI requests in LOW with usage included in your \
                             ChatGPT plan or credits balance. LOW is free and adds no charge.";
/// While the browser is open.
pub const WAITING: &str = "Finish signing in in your browser.";
pub const OPEN_AGAIN: &str = "Open the page again";
/// Ask for the consent page again, to allow plan use.
pub const ENABLE: &str = "Enable ChatGPT plan usage";
/// Register LOW again instead of reusing the saved registration.
pub const REGISTER_AGAIN: &str = "Register again";
pub const SIGN_OUT: &str = "Sign out";
pub const SIGNING_OUT: &str = "Signing out";
/// The first sign-in that allows plan use, once.
pub const WELCOME_TITLE: &str = "You're using your ChatGPT plan";
pub const WELCOME_BODY: &str =
    "Eligible AI requests in LOW use your ChatGPT plan. You can manage usage in ChatGPT settings.";
pub const WELCOME_OK: &str = "Got it";
/// Beside the model picker when the session uses the plan.
pub const USING_PLAN: &str = "Using ChatGPT plan";
pub const MANAGE_USAGE: &str = "Manage usage";
pub const NOT_SIGNED_IN: &str = "Not signed in";
pub const EXPIRED: &str = "Your ChatGPT sign-in has expired or was disconnected. Sign in again.";
/// Signed out here, but OpenAI did not confirm the revocation.
pub const NOT_CONFIRMED: &str = "Signed out on this computer. OpenAI did not confirm it; you can \
                                 disconnect LOW in ChatGPT settings.";

/// Another account of the plan, as its own `[providers]` slot.
pub const ADD_ACCOUNT: &str = "Add another ChatGPT account";
pub const ACCOUNT_NAME: &str = "Account name";
pub const ADD_ACCOUNT_HELP: &str = "A name for the account in config.toml, such as \
                                    chatgpt-work. Requests use the account of the model you \
                                    choose; LOW never switches accounts by itself.";
pub const SAVE_AND_SIGN_IN: &str = "Save and sign in";

/// Provider ids a new account cannot take, besides those in `[providers]`.
pub const BUILT_IN: [&str; 8] = [
    "anthropic",
    "openai",
    "openrouter",
    "venice",
    "ollama",
    "local",
    "claude",
    CHATGPT,
];

/// Why `name` cannot name a new account: empty, other characters than letters, digits,
/// `-` and `_`, or an id in use (built in or in `[providers]`).
pub fn name_problem<'a>(name: &str, taken: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return Some("Type a name.".into());
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Some("Use letters, digits, - and _ only.".into());
    }
    if BUILT_IN.contains(&name) || taken.into_iter().any(|t| t == name) {
        return Some(format!("{name} is taken already."));
    }
    None
}

/// "Signed in as ada@example.com".
pub fn signed_in_as(label: &str) -> String {
    format!("Signed in as {label}")
}

/// Signed in, but the sign-in does not allow plan use.
pub fn plan_off(label: &str) -> String {
    format!(
        "Signed in as {label}, but ChatGPT plan use isn't enabled for LOW. Enable it, or use an \
         API key."
    )
}

/// What to call an account: its label, else its email, else "your account".
pub fn label(a: &AccountInfo) -> &str {
    a.label
        .as_deref()
        .or(a.email.as_deref())
        .unwrap_or("your account")
}

/// Signed in, with plan use allowed: models can be listed and used.
pub fn plan_ready(a: &AccountInfo) -> bool {
    a.state == SignInState::SignedIn && a.plan_usage
}

/// The status line of an account, in the plan's words.
pub fn status(a: &AccountInfo) -> String {
    match a.state {
        SignInState::SignedIn if a.plan_usage => signed_in_as(label(a)),
        SignInState::SignedIn => plan_off(label(a)),
        SignInState::Expired => EXPIRED.to_string(),
        SignInState::SignedOut | SignInState::None => NOT_SIGNED_IN.to_string(),
    }
}

/// A sign-in job's message when it was cancelled, whoever cancelled it.
pub fn is_cancelled(message: &str) -> bool {
    matches!(
        message
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase()
            .as_str(),
        "cancelled" | "canceled"
    )
}

/// The job that signs in to `provider`.
pub fn sign_in_spec(provider: &str, consent: bool, fresh: bool) -> JobSpec {
    JobSpec::SignIn {
        provider: provider.to_string(),
        consent,
        fresh,
    }
}

/// A sign-in waiting for the browser.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignInWait {
    /// The host's job, once it is known to have started.
    pub job: Option<JobId>,
    /// The page the job asked to open; opened once, and again only with "Open the page
    /// again".
    pub url: Option<String>,
    /// Cancel was pressed; the job has not said it stopped yet.
    pub cancelling: bool,
}

impl SignInWait {
    /// The job reported its page: the URL to open now, the first time only (and not once
    /// it is being cancelled).
    pub fn open(&mut self, url: &str) -> Option<String> {
        if self.url.is_some() {
            return None;
        }
        self.url = Some(url.to_string());
        (!self.cancelling).then(|| url.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(state: SignInState, plan: bool) -> AccountInfo {
        AccountInfo {
            state,
            label: Some("ada@example.com".into()),
            email: Some("ada@example.com".into()),
            plan_usage: plan,
        }
    }

    #[test]
    fn the_words_are_the_plans() {
        assert_eq!(
            status(&account(SignInState::SignedIn, true)),
            "Signed in as ada@example.com"
        );
        assert_eq!(
            status(&account(SignInState::SignedIn, false)),
            "Signed in as ada@example.com, but ChatGPT plan use isn't enabled for LOW. Enable \
             it, or use an API key."
        );
        assert_eq!(
            status(&account(SignInState::Expired, false)),
            "Your ChatGPT sign-in has expired or was disconnected. Sign in again."
        );
        assert_eq!(
            status(&account(SignInState::SignedOut, false)),
            "Not signed in"
        );
        assert_eq!(status(&AccountInfo::default()), "Not signed in");
        assert_eq!(label(&AccountInfo::default()), "your account");
        for words in [CONTINUE, CARD_TITLE, CARD_BODY, WAITING, WELCOME_BODY] {
            assert!(!words.contains("Codex") && !words.contains("Sign in with OpenAI"));
            assert!(!words.contains("Powered by"));
        }
    }

    #[test]
    fn the_page_opens_once_and_not_after_cancel() {
        let mut w = SignInWait::default();
        assert_eq!(
            w.open("http://127.0.0.1:1/auth/start?a=x").as_deref(),
            Some("http://127.0.0.1:1/auth/start?a=x")
        );
        assert_eq!(w.open("http://127.0.0.1:1/auth/start?a=x"), None);
        let mut w = SignInWait {
            cancelling: true,
            ..Default::default()
        };
        assert_eq!(w.open("http://127.0.0.1:1/auth/start?a=y"), None);
        assert!(w.url.is_some());
        assert!(is_cancelled("Cancelled."));
        assert!(is_cancelled("cancelled"));
        assert!(!is_cancelled("Sign-in timed out."));
    }
}
