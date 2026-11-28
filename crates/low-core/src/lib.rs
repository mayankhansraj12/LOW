//! LOW core: configuration, secrets, the agent engine, context management,
//! tools, permissions and sessions.

pub mod auth;
pub mod bench;
pub mod catalog;
pub mod changes;
pub mod clock;
pub mod commands;
pub mod config;
pub mod context;
pub mod diagnostics;
pub mod engine;
pub mod files;
pub mod host;
pub mod host_models;
pub mod ipc;
pub mod jobs;
pub mod local;
pub mod local_gate;
pub mod local_hub;
pub mod local_provider;
pub mod memory;
pub mod models;
pub mod permissions;
pub mod project;
pub mod prompt;
pub mod secrets;
pub mod session;
pub mod settings;
pub mod setup;
#[cfg(test)]
mod testserver;
pub mod tools;
pub mod trust;
pub mod wiring;
