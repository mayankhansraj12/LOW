//! Background commands (plan-windows-shell 2.3): `bash` with `background` starts one,
//! `bash_output` reads it, `bash_kill` stops it, and each ends when the session closes.
//! One [`ProcTable`] per engine; ids are `b1`, `b2`, …, never reused.
//!
//! - **Limits.** At most `[shell] background_max` run at once; a sub-agent starts none.
//! - **Output.** Each command's cleaned output goes to `<session>/spill/b1.txt`, at most
//!   [`LOG_CAP`]; the last [`TAIL`] bytes stay in memory for frontends.
//! - **Events.** [`low_types::Event::Process`] on start, on each change of state, and a
//!   busy command's counters at most once a second. A quiet one sends nothing, and no
//!   timer runs for it.
//! - **The model** hears when one ended with its next request ([`ProcTable::notes`]), and
//!   in a new context epoch which ones still run.
//! - **The end.** The session's close stops every tree; a rewind stops the ones started
//!   after its point ([`ProcTable::stop_after`]); hibernation waits while one runs.
//!
//! The foreground limit of a `bash` call ([`Limits`]) is here too: the engine sets it from
//! `[shell]` around each call ([`with_limits`]).

mod log;
mod table;

pub use log::{LOG_CAP, READ_CAP, TAIL, read_log};
pub use table::{AT_ONCE, EVERY, ProcRead, ProcTable, ReadError, TERM_GRACE};
pub(crate) use table::{Meta, Proc};

use std::time::Duration;

/// A foreground command's time limits (`[shell] timeout_secs`, `max_timeout_secs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// When the call sets none.
    pub default_secs: u64,
    /// The most a call may ask for.
    pub max_secs: u64,
}

impl Limits {
    pub fn of(cfg: &crate::config::ShellConfig) -> Limits {
        Limits {
            default_secs: cfg.timeout(),
            max_secs: cfg.max_timeout(),
        }
    }

    /// The limit of a call that asked for `asked_ms` (or none): at least a second, at most
    /// the maximum.
    pub fn timeout(&self, asked_ms: Option<u64>) -> Duration {
        let max = self.max_secs.max(1) * 1000;
        Duration::from_millis(
            asked_ms
                .unwrap_or(self.default_secs * 1000)
                .clamp(1000, max),
        )
    }

    pub fn max(&self) -> Duration {
        Duration::from_secs(self.max_secs.max(1))
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::of(&crate::config::ShellConfig::default())
    }
}

tokio::task_local! {
    static LIMITS: Limits;
}

/// Run `fut` (a tool call) with `limits`: `bash` reads them with [`limits`]. The engine
/// wraps each call, so a change to `[shell]` applies to an open session's next call.
pub fn with_limits<F: std::future::Future>(
    limits: Limits,
    fut: F,
) -> tokio::task::futures::TaskLocalFuture<Limits, F> {
    LIMITS.scope(limits, fut)
}

/// The limits of the call running now ([`with_limits`]); `[shell]`'s defaults outside one.
pub fn limits() -> Limits {
    LIMITS.try_with(|l| *l).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_gets_the_default_and_at_most_the_maximum() {
        let l = Limits {
            default_secs: 120,
            max_secs: 600,
        };
        assert_eq!(l.timeout(None), Duration::from_secs(120));
        assert_eq!(l.timeout(Some(10)), Duration::from_secs(1));
        assert_eq!(l.timeout(Some(900_000)), Duration::from_secs(600));
        assert_eq!(limits(), Limits::default());
    }

    #[tokio::test]
    async fn the_engine_sets_them_around_a_call() {
        let l = Limits {
            default_secs: 5,
            max_secs: 9,
        };
        assert_eq!(with_limits(l, async { limits() }).await, l);
    }
}
