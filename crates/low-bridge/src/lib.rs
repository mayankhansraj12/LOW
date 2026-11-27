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
//! | `dispatch` | typed requests to [`Host`] calls, errors, per-session ordering |
//! | `session_view` | one view task per attached session, coalescing to 30 updates a second |
//! | `patch` | cell versions to `CellPatch`es |
//! | `md` | `low_view` markdown to wire blocks |
//! | [`mock`] | `--mock`: a scripted model |
//! | `stdio` | reader and writer tasks |
//! | `jobs`, `settings` | jobs; settings, preferences, themes, keys and rules |
//! | `term` | terminal frames |
//! | `changes` | changed files and their diffs |
//!
//! Until those land, [`Bridge`] answers `shutdown`, rejects unknown methods and bad params
//! as the protocol says, forwards [`low_types::AppEvent`]s as `app.event`, and answers
//! everything else with `unsupported`.

pub mod wire;

mod changes;
mod dispatch;
mod jobs;
mod md;
pub mod mock;
mod patch;
mod session_view;
mod settings;
mod stdio;
mod term;

pub use mock::MockScript;
pub use stdio::serve_stdio;

use low_core::host::{Host, HostConfig};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;
use wire::{Envelope, Notification, Request, RpcError};

pub struct BridgeConfig {
    pub host: HostConfig,
    /// `--mock`: scripted model replies instead of real models.
    pub mock: Option<MockScript>,
}

/// The protocol server around one [`Host`]. Cheap to clone.
#[derive(Clone)]
pub struct Bridge {
    inner: Arc<Inner>,
}

struct Inner {
    host: Host,
    out: mpsc::Sender<String>,
    shut_down: AtomicBool,
}

impl Bridge {
    /// Start the host and forward its events to `out` as lines (without the newline).
    /// Must be called inside a tokio runtime.
    pub fn start(cfg: BridgeConfig, out: mpsc::Sender<String>) -> Bridge {
        // R1 installs a TargetFactory for `cfg.mock` before the host starts.
        let BridgeConfig { host, mock: _ } = cfg;
        let (host, mut events) = Host::start(host);
        let tx = out.clone();
        tokio::spawn(async move {
            while let Some(e) = events.recv().await {
                if tx.send(Notification::AppEvent(e).to_line()).await.is_err() {
                    break;
                }
            }
        });
        Bridge {
            inner: Arc::new(Inner {
                host,
                out,
                shut_down: AtomicBool::new(false),
            }),
        }
    }

    pub fn host(&self) -> &Host {
        &self.inner.host
    }

    /// Handle one line from the client. The reply goes to `out`. A line that is not a
    /// request with an `id` is logged and dropped: there is no id to answer.
    pub async fn handle(&self, line: &str) {
        let env: Envelope = match serde_json::from_str(line) {
            Ok(e) => e,
            Err(e) => {
                tracing::warn!("ignoring a line that is not a message: {e}");
                return;
            }
        };
        let (Some(id), Some(method)) = (env.id, env.method.as_deref()) else {
            tracing::warn!("ignoring a message without both an id and a method");
            return;
        };
        let reply = match Request::parse(method, env.params) {
            Ok(req) => self.dispatch(req).await,
            Err(e) => Err(e),
        };
        let line = match reply {
            Ok(result) => Envelope::ok(id, result),
            Err(e) => Envelope::err(id, e),
        }
        .to_line();
        let _ = self.inner.out.send(line).await;
    }

    async fn dispatch(&self, req: Request) -> Result<Value, RpcError> {
        match req {
            Request::Shutdown(_) => {
                self.shutdown().await;
                self.inner.shut_down.store(true, Ordering::SeqCst);
                Ok(wire::to_exact_value(&wire::Empty {}))
            }
            other => Err(RpcError::unsupported(other.method())),
        }
    }

    /// Close every session and stop the local servers this host started.
    pub async fn shutdown(&self) {
        self.inner.host.shutdown().await;
    }

    /// A `shutdown` request was answered: stop reading.
    pub fn is_shut_down(&self) -> bool {
        self.inner.shut_down.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_core::config::Paths;
    use serde_json::json;
    use wire::ErrorKind;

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
    async fn answers_with_protocol_errors_until_the_server_lands() {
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

        let line = r#"{"jsonrpc":"2.0","id":3,"method":"projects.list"}"#;
        let r = reply(&b, &mut rx, line).await;
        assert_eq!(r.error.unwrap().kind, ErrorKind::Unsupported);

        // Not a request: dropped without a reply.
        b.handle("not json").await;
        b.handle(r#"{"method":"projects.list","params":{}}"#).await;

        let r = reply(&b, &mut rx, r#"{"id":4,"method":"shutdown","params":{}}"#).await;
        assert_eq!(r.id, Some(4));
        assert_eq!(r.result, Some(json!({})));
        assert!(b.is_shut_down());
        let _ = std::fs::remove_dir_all(&home);
    }
}
