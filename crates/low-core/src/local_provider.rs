//! The provider of a `local/<id>` session: it asks the local models hub
//! ([`crate::local_hub`]) for the model's server before each request, so a session opens
//! without starting one, and talks to that server as an OpenAI-compatible one.
//!
//! Seam S0: nothing here yet.
