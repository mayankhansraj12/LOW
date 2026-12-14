//! The sandbox's network allowlist (plan-windows-shell 2.5): one proxy per session, made
//! at its first sandboxed command with `[sandbox] network = "allowlist"`, on 127.0.0.1 (and
//! a Unix socket for bubblewrap). It decides by host name only. A new domain is held while
//! the engine asks the user. Stub: lane K2 fills it (`netproxy/{http,socks,rules,sets}.rs`);
//! until then there is no proxy and nothing asks.

use tokio::sync::{mpsc, oneshot};

/// A sandboxed command tried to reach a domain the allowlist does not hold; the
/// connection waits (up to 30 s) for the user's answer.
#[derive(Debug)]
pub struct DomainAsk {
    /// `registry.npmjs.org`.
    pub domain: String,
    /// The foreground `bash` call that asks.
    pub call: String,
    pub reply: oneshot::Sender<DomainAnswer>,
}

/// The user's answer to a [`DomainAsk`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainAnswer {
    /// For this command.
    Once,
    /// For the rest of the session (logged, so a resumed session allows it again).
    Session,
    Deny,
}

/// The session's proxy.
#[derive(Debug, Default)]
pub struct Proxy {}

impl Proxy {
    pub fn new() -> Proxy {
        Proxy {}
    }

    /// The asks the engine answers, taken once; `None` when nothing will ask (no proxy).
    pub fn take_asks(&self) -> Option<mpsc::UnboundedReceiver<DomainAsk>> {
        None
    }

    /// Allow `domain` for the rest of the session (an answer, or a resumed session's log).
    pub fn allow_session(&self, _domain: &str) {}
}
