//! What has gone wrong for a session or for the whole app, for the banners of ui-spec.md
//! 6.11, and where a session's model runs.
//!
//! The engine and the host say a session has a problem with [`crate::Event::Problem`]
//! (and [`crate::Snapshot::problem`]), and that config.toml does not read with
//! [`crate::AppEvent::ConfigProblem`]. Frontends turn them into words and buttons; the
//! types carry only the facts those words need. Seam S3: nothing sends them yet.

use serde::{Deserialize, Serialize};

/// Why a session cannot go on as it is: one per row of ui-spec.md 6.11 that has a
/// session banner or an error block. At most one at a time; the latest replaces the one
/// before, and `Event::Problem(None)` clears it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionProblem {
    /// A local model could not be loaded: "bonsai-2.5-27b could not be loaded.", with the
    /// server log's last lines in a disclosure. `model` is the local id.
    LoadFailed {
        model: String,
        /// The server log's last lines, oldest first.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        log_tail: Vec<String>,
    },
    /// Not enough memory, known before loading: "Not enough memory for bonsai-2.5-27b. It
    /// needs 11.2 GB; 10.6 GB is available.", then one row per remedy.
    NoMemory {
        model: String,
        needed_mb: u64,
        available_mb: u64,
        /// What would make it fit, from the fit plan, in the order to offer them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        remedies: Vec<MemoryRemedy>,
    },
    /// The model's server stopped during the session: "The model stopped (exit code 137).
    /// The system may have run out of memory. It will re-read 18K tokens, about 2.5 min,
    /// when it starts again."
    ModelStopped {
        model: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        /// The tokens it reads again when it starts.
        reread_tokens: u32,
        /// How long that takes at the model's reading speed, when it is known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reread_secs: Option<u32>,
    },
    /// No connection to a cloud provider: "No connection to api.anthropic.com."
    Offline {
        /// The provider id.
        provider: String,
        /// The host that did not answer, e.g. `api.anthropic.com`.
        host: String,
    },
    /// "Anthropic rejected the key (401)."
    KeyRejected {
        /// The provider id.
        provider: String,
        /// The HTTP status, when there was one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<u16>,
    },
    /// "llama.cpp was not found. Local models need it."
    LlamaMissing,
    /// "The context is full. Compact it to continue." (automatic compaction is off).
    ContextFull,
    /// "The folder ~/code/api-server was not found." The composer is disabled.
    FolderMissing { path: String },
}

/// One way to make a local model fit (ui-spec.md 6.11, "Not enough memory").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MemoryRemedy {
    /// "Use a 32K context (needs 8.9 GB)".
    Context { ctx: u32, needed_mb: u64 },
    /// "Use a q8_0 KV cache (needs 9.6 GB)".
    KvCache { kv: String, needed_mb: u64 },
    /// "Pick a smaller file".
    SmallerFile,
    /// "Close other applications, then try again".
    CloseApps,
}

/// config.toml does not read, and LOW runs on defaults: "config.toml has an error on line
/// 14: expected a string."
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigProblem {
    /// The file, as the user would write it (`~/.config/low/config.toml`).
    pub file: String,
    /// The line the error is on, when the parser says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// What is wrong, e.g. `expected a string`.
    pub message: String,
}

/// The other LOW process that has a session open, from the session's lock: "This session
/// is open elsewhere. It is in use by low in a terminal (process 4242)." (ui-spec.md 6.12).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Holder {
    pub pid: u32,
    /// The program, as its lock names it: `app`, `terminal`, or from older versions
    /// `interactive` or `headless`. `None` when the lock does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

impl std::fmt::Display for Holder {
    /// `terminal, pid 4242`, or `pid 4242`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.app {
            Some(app) => write!(f, "{app}, pid {}", self.pid),
            None => write!(f, "pid {}", self.pid),
        }
    }
}

/// Where a session's model runs, which its icon tells (`chip`, `cloud`, `server`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelPlace {
    /// On this computer: a llama-server LOW runs.
    Local,
    /// A cloud provider, with a key or a sign-in.
    Cloud,
    /// A server the user runs, named in `[providers]`.
    Server,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_round_trip_with_a_kind() {
        for p in [
            SessionProblem::LoadFailed {
                model: "bonsai".into(),
                log_tail: vec!["error: out of memory".into()],
            },
            SessionProblem::NoMemory {
                model: "bonsai".into(),
                needed_mb: 11_469,
                available_mb: 10_854,
                remedies: vec![
                    MemoryRemedy::Context {
                        ctx: 32_768,
                        needed_mb: 9_114,
                    },
                    MemoryRemedy::KvCache {
                        kv: "q8_0".into(),
                        needed_mb: 9_830,
                    },
                    MemoryRemedy::SmallerFile,
                    MemoryRemedy::CloseApps,
                ],
            },
            SessionProblem::ModelStopped {
                model: "bonsai".into(),
                exit_code: Some(137),
                reread_tokens: 18_000,
                reread_secs: Some(150),
            },
            SessionProblem::Offline {
                provider: "anthropic".into(),
                host: "api.anthropic.com".into(),
            },
            SessionProblem::KeyRejected {
                provider: "anthropic".into(),
                status: Some(401),
            },
            SessionProblem::LlamaMissing,
            SessionProblem::ContextFull,
            SessionProblem::FolderMissing {
                path: "~/code/api-server".into(),
            },
        ] {
            let s = serde_json::to_string(&p).unwrap();
            assert!(s.starts_with("{\"kind\":"), "{s}");
            assert_eq!(serde_json::from_str::<SessionProblem>(&s).unwrap(), p);
        }
        assert_eq!(
            serde_json::to_string(&SessionProblem::LlamaMissing).unwrap(),
            r#"{"kind":"llama_missing"}"#
        );
        let c = ConfigProblem {
            file: "~/.config/low/config.toml".into(),
            line: Some(14),
            message: "expected a string".into(),
        };
        let s = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<ConfigProblem>(&s).unwrap(), c);
        assert_eq!(
            serde_json::to_string(&ModelPlace::Server).unwrap(),
            "\"server\""
        );
    }
}
