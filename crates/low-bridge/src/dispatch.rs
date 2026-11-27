//! Typed requests to [`low_core::host::Host`] calls (package R1): the match over
//! [`crate::wire::Request`], host errors mapped to error kinds (`locked`, `open_failed`,
//! `unknown_session`, ...), and the rule that operations on one session run in order.
