//! The host side of the LOW app protocol: `low host --stdio`.
//!
//! The macOS app starts the bundled `low` as `low host --stdio` and exchanges JSON lines
//! with it: requests and responses in JSON-RPC 2.0 shapes, and notifications from the host.
//! `docs/bridge-protocol.md` is the specification and [`wire`] holds every message type.
//!
//! Each module has one owner, so the server can be built in parallel:
//!
//! | Module | What |
//! |---|---|
//! | [`wire`] | every message type: the contract |
//! | `dispatch` | typed requests to [`Host`] calls, errors, per-session ordering; the one `handle` function each module below plugs in with |
//! | `session_view` | one view task per attached session, coalescing to 30 updates a second |
//! | `patch` | cell versions to `CellPatch`es |
//! | `md` | `low_view` markdown to wire blocks |
//! | [`mock`] | `--mock`: a scripted model |
//! | `stdio` | reader and writer tasks, the `app.event` forwarder |
//! | `jobs`, `settings` | jobs; settings, preferences, themes, keys and rules |
//! | `local_ops` | the models to choose; running and stopping local models |
//! | `term` | terminal frames |
//! | `changes` | changed files and their diffs |
//! | `mcp` | MCP servers |
//! | `sandbox` | the OS sandbox's status |
//! | `update` | "Check for updates" |
//!
//! Methods whose module is not written yet are answered `unsupported`.

pub mod wire;

mod attach;
mod changes;
mod diagnostics;
mod dispatch;
mod harness;
mod jobs;
mod local_ops;
mod mcp;
mod md;
pub mod mock;
mod patch;
mod permissions;
mod sandbox;
mod session_view;
mod settings;
mod stdio;
mod term;
mod update;
mod usage;

pub use mock::MockScript;
pub use stdio::{serve, serve_stdio};

use low_core::host::{Host, HostConfig};
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

pub struct BridgeConfig {
    pub host: HostConfig,
    /// `--mock`: scripted model replies instead of real models.
    pub mock: Option<MockScript>,
}

/// The protocol server around one [`Host`]. Cheap to clone.
#[derive(Clone)]
pub struct Bridge {
    ctx: Arc<dispatch::Ctx>,
}

impl Bridge {
    /// Start the host and send every line for the client (replies and notifications,
    /// without the newline) to `out`. Must be called inside a tokio runtime.
    pub fn start(cfg: BridgeConfig, out: mpsc::Sender<String>) -> Bridge {
        Self::start_with(cfg, stdio::Out::Plain(out))
    }

    pub(crate) fn start_with(cfg: BridgeConfig, out: stdio::Out) -> Bridge {
        Bridge {
            ctx: dispatch::Ctx::start(cfg, out),
        }
    }

    pub fn host(&self) -> &Host {
        &self.ctx.host
    }

    /// Handle one line from the client and wait until its reply is queued. A line that is
    /// not a request with an `id` is logged and dropped: there is no id to answer.
    pub async fn handle(&self, line: &str) {
        if let Some(done) = self.ctx.submit(line) {
            let _ = done.await;
        }
    }

    /// Start handling one line and return at once (the stdio reader).
    pub(crate) fn submit(&self, line: &str) {
        let _ = self.ctx.submit(line);
    }

    /// What `shutdown` does, without the reply: answer the requests still running with
    /// `cancelled`, close every session and stop the local servers this host started.
    pub async fn shutdown(&self) {
        self.ctx.stop().await;
    }

    /// A `shutdown` request was answered: stop reading.
    pub fn is_shut_down(&self) -> bool {
        self.ctx.is_shut_down()
    }

    pub(crate) fn stopped(&self) -> watch::Receiver<bool> {
        self.ctx.stopped()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_core::config::Paths;
    use serde_json::json;
    use wire::{Envelope, ErrorKind};

    fn bridge(tag: &str) -> (std::path::PathBuf, Bridge, mpsc::Receiver<String>) {
        let home = std::env::temp_dir().join(format!("low-bridge-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let (tx, rx) = mpsc::channel(16);
        let cfg = BridgeConfig {
            host: HostConfig::new(paths),
            mock: None,
        };
        (home, Bridge::start(cfg, tx), rx)
    }

    async fn reply(b: &Bridge, rx: &mut mpsc::Receiver<String>, line: &str) -> Envelope {
        b.handle(line).await;
        serde_json::from_str(&rx.recv().await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn answers_requests_and_rejects_what_is_not_one() {
        let (home, b, mut rx) = bridge("errors");
        let r = reply(&b, &mut rx, r#"{"id":1,"method":"nope","params":{}}"#).await;
        assert_eq!(r.id, Some(1));
        assert_eq!(r.error.unwrap().kind, ErrorKind::UnknownMethod);

        let r = reply(
            &b,
            &mut rx,
            r#"{"id":2,"method":"session.attach","params":{}}"#,
        )
        .await;
        assert_eq!(r.error.unwrap().kind, ErrorKind::BadParams);

        // `jsonrpc` is ignored and a missing `params` reads as `{}`.
        let line = r#"{"jsonrpc":"2.0","id":3,"method":"projects.list"}"#;
        let r = reply(&b, &mut rx, line).await;
        assert_eq!(r.result, Some(json!({"projects": []})));

        // Package R2's jobs: nothing running, nothing to resume.
        let r = reply(&b, &mut rx, r#"{"id":4,"method":"jobs.list","params":{}}"#).await;
        assert_eq!(r.result, Some(json!({"jobs": []})));

        // Not a request: dropped without a reply.
        b.handle("not json").await;
        b.handle(r#"{"method":"projects.list","params":{}}"#).await;

        let r = reply(&b, &mut rx, r#"{"id":5,"method":"shutdown","params":{}}"#).await;
        assert_eq!(r.id, Some(5));
        assert_eq!(r.result, Some(json!({})));
        assert!(b.is_shut_down());
        let _ = std::fs::remove_dir_all(&home);
    }
}
