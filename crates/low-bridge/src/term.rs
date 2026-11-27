//! `term.*` and `term.frame` (package R3): the terminal interface (`TuiSession`) drawn into
//! a ratatui `TestBackend` on a second attach of the session's engine. Redraws when the
//! session, the size or the input changed, at most 25 times a second, and sends the rows
//! that differ from the last frame sent.
