//! The local models hub: the one place that starts, stops and tracks llama-servers, one
//! per [`crate::host::Host`].
//!
//! A server starts only when a turn or a compaction needs it, or on an explicit Run;
//! opening, resuming, listing models and pre-warming never start one. Every caller of a
//! load joins the same task, which the hub owns. The hub reports each server's
//! [`ServerEvent`]s as [`LocalEvent`]s and keeps its [`LocalState`].
//!
//! Seam S0: only the shared types are here yet.

pub use low_types::LocalState;
use low_types::ServerEvent;

/// One event of a local model's server, as the hub broadcasts it to the host and to the
/// engines of the sessions that use the model.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalEvent {
    /// The local model id, e.g. `granite-4.2-3b`.
    pub model: String,
    pub event: ServerEvent,
}
