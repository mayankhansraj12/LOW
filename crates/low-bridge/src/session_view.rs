//! One view task per attached session (package R1): it holds the session's
//! `low_view` state and the engine's event receiver, folds events in, and emits at most one
//! `session.update` every 33 ms (250 ms when only reading progress changed). It reserves a
//! writer slot before building an update, so a slow client gets the latest state once
//! instead of a backlog, and it never wakes up when nothing happens.
