//! Handles for the model (plan-frontier 3.5): each tool result begins with its handle on
//! its own line (`[#6.3]`), written when the result enters the transcript and never
//! afterwards, and `recall` reads a message or a result back by handle. The grammar is
//! [`low_types::refs::Handle`].
//!
//! Stubs until KIT fills them: no prefix is written, so no request changes.

use low_types::{Handle, TranscriptItem};

/// The line to put before the result of call `call` (from 1) of turn `turn`: `[#6.3]`,
/// or `None` to write nothing. `None` until KIT turns handles on.
pub fn result_prefix(turn: u32, call: u32) -> Option<String> {
    let _ = Handle::call(turn, call);
    None
}

/// The text a handle names in a session's items: a turn's message and answer, a call's
/// result, or lines of its full output. `None` until KIT writes `recall`.
pub fn recall(items: &[TranscriptItem], handle: &Handle) -> Option<String> {
    let _ = (items, handle);
    None
}
