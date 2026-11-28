//! Signing in to account-based providers: Sign in with ChatGPT, so requests use the
//! user's ChatGPT plan.
//!
//! - [`oauth`]: the endpoints, the authorize URL and the token requests.
//! - [`pkce`]: random values and the PKCE challenge.
//! - [`loopback`]: the browser's way back, a one-shot HTTP listener on `127.0.0.1`.
//! - [`jwt`]: checking the ID token against OpenAI's published keys.
//! - [`host_id`]: this computer's stable `ext_agent_host_id`.
//! - [`record`]: one saved account per provider slot, through [`crate::secrets::Keys`].
//! - [`chatgpt`]: sign-in, sign-out, renewing tokens and the model list.
//!
//! - [`fake`] (tests, or the `testkit` feature): a fake OpenAI on `127.0.0.1`.
//!
//! Tokens never appear in URLs, logs, `config.toml`, the bridge or job specs.

pub mod chatgpt;
#[cfg(any(test, feature = "testkit"))]
pub mod fake;
pub mod host_id;
pub mod jwt;
pub mod loopback;
pub mod oauth;
pub mod pkce;
pub mod record;
