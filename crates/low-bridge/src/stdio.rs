//! The transport (package R1): one reader task parsing the client's lines (each request
//! runs in its own task, with the operations of one session kept in order by `dispatch`),
//! one writer task that owns the output and is fed by a bounded channel, and the forwarder
//! that turns the host's [`AppEvent`]s into `app.event` notifications.
//!
//! Library code never prints to stdout: it carries nothing but protocol lines.

use crate::session_view::Views;
use crate::wire::Notification;
use crate::{Bridge, BridgeConfig};
use low_types::{AppEvent, SessionId, SessionStatus};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, BufWriter};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::time::Instant;

/// Lines waiting for the writer. Bounded, so a client that stops reading holds the host
/// back instead of growing its memory.
const OUT_QUEUE: usize = 256;

/// Status changes of a session that is not attached go out at most this often.
pub(crate) const BACKGROUND_STATUS_INTERVAL: Duration = Duration::from_millis(250);

/// How long the host waits for its last lines to be written when it stops.
const LAST_WRITE: Duration = Duration::from_secs(2);

/// One line for the writer, and who wants to know once it was written.
pub(crate) struct Line {
    pub text: String,
    pub written: Option<oneshot::Sender<()>>,
}

/// Where lines for the client go.
///
/// `Acked` is the stdio writer, which reports when a line was written, so a session view
/// keeps at most one update in flight: a stalled client gets the latest state once, not a
/// backlog. `Plain` is a channel the embedder reads ([`Bridge::start`]); a line counts as
/// written once it is queued.
#[derive(Clone)]
pub(crate) enum Out {
    Plain(mpsc::Sender<String>),
    Acked(mpsc::Sender<Line>),
}

pub(crate) type Reserve = Pin<Box<dyn Future<Output = Option<Permit>> + Send>>;

impl Out {
    /// Queue a line (a reply or a notification). False when the writer is gone.
    pub async fn send(&self, text: String) -> bool {
        match self {
            Out::Plain(tx) => tx.send(text).await.is_ok(),
            Out::Acked(tx) => tx
                .send(Line {
                    text,
                    written: None,
                })
                .await
                .is_ok(),
        }
    }

    /// Wait for room in the writer's queue. `None` when the writer is gone.
    pub fn reserve(&self) -> Reserve {
        let out = self.clone();
        Box::pin(async move {
            match out {
                Out::Plain(tx) => tx.reserve_owned().await.ok().map(Permit::Plain),
                Out::Acked(tx) => tx.reserve_owned().await.ok().map(Permit::Acked),
            }
        })
    }

    /// Resolves once every line queued so far was written (or the writer is gone).
    pub async fn flushed(&self) {
        if let Out::Acked(tx) = self {
            let (done, wait) = oneshot::channel();
            let line = Line {
                text: String::new(),
                written: Some(done),
            };
            if tx.send(line).await.is_ok() {
                let _ = wait.await;
            }
        }
    }
}

/// A reserved place in the writer's queue.
pub(crate) enum Permit {
    Plain(mpsc::OwnedPermit<String>),
    Acked(mpsc::OwnedPermit<Line>),
}

impl Permit {
    /// Queue the line; the receiver resolves once it was written.
    pub fn send(self, text: String) -> oneshot::Receiver<()> {
        let (done, wait) = oneshot::channel();
        match self {
            Permit::Plain(p) => {
                p.send(text);
                let _ = done.send(());
            }
            Permit::Acked(p) => {
                p.send(Line {
                    text,
                    written: Some(done),
                });
            }
        }
        wait
    }
}

/// Serve the protocol on stdin and stdout until stdin closes or `shutdown` is answered,
/// then close every session. stdout carries only protocol lines; logs go to stderr.
///
/// While it serves, it listens on the app socket (`low_core::ipc`): `low app` and `/app` in
/// a terminal reach the Mac app through it, as `host.external`.
pub async fn serve_stdio(cfg: BridgeConfig) -> anyhow::Result<()> {
    serve_with(cfg, tokio::io::stdin(), tokio::io::stdout(), true).await
}

/// [`serve_stdio`] on any pair of streams (tests use `tokio::io::duplex`), without the
/// app socket.
pub async fn serve<R, W>(cfg: BridgeConfig, input: R, output: W) -> anyhow::Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    serve_with(cfg, input, output, false).await
}

/// How the Mac app names itself on the app socket.
const MAC_APP: &str = "LOW.app";

/// Listen on the app socket for `bridge`: a handed-over server is adopted, a named folder
/// becomes a project, and the request goes to the app as `host.external`. `None` when
/// another app listens already.
pub(crate) async fn listen_for_others(bridge: &Bridge) -> Option<low_core::ipc::Listener> {
    use low_core::ipc::{self, IpcReply};
    let ctx = bridge.ctx.clone();
    let paths = ctx.host.paths().clone();
    let on = move |msg: ipc::IpcMsg| {
        let Some(request) = msg.request() else {
            return IpcReply::ok(MAC_APP);
        };
        if let low_types::ExternalRequest::Open {
            project,
            owned_server,
            ..
        } = &request
        {
            if let Some(model) = owned_server {
                ctx.host.local_hub().adopt(model);
            }
            // A very broad folder (the home folder) is left for the app to add, after its
            // question ("This is your home folder."), unless it is a project already.
            let ask_first = |folder: &std::path::Path| {
                ctx.host.broad(folder).is_some()
                    && !ctx.host.projects().iter().any(|p| p.path == folder)
            };
            if let Some(folder) = project
                && !ask_first(folder)
                && let Err(e) = ctx.host.add_project(folder)
            {
                return IpcReply::refused(
                    MAC_APP,
                    format!("cannot open {}: {e}", folder.display()),
                );
            }
        }
        ctx.raise(AppEvent::External(request));
        IpcReply::ok(MAC_APP)
    };
    match ipc::listen(&paths, on).await {
        Ok(l) => Some(l),
        Err(e) => {
            tracing::warn!("other LOW programs cannot reach this app: {e}");
            None
        }
    }
}

async fn serve_with<R, W>(
    cfg: BridgeConfig,
    input: R,
    output: W,
    listen: bool,
) -> anyhow::Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<Line>(OUT_QUEUE);
    let out = Out::Acked(tx);
    let bridge = Bridge::start_with(cfg, out.clone());
    let listener = if listen {
        listen_for_others(&bridge).await
    } else {
        None
    };
    tokio::spawn(write_lines(rx, output));
    let mut input = BufReader::new(input);
    let mut stopped = bridge.stopped();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let read = tokio::select! {
            r = input.read_until(b'\n', &mut buf) => r,
            _ = stopped.wait_for(|s| *s) => break,
        };
        match read {
            Ok(0) => break,
            Ok(_) => match std::str::from_utf8(&buf) {
                Ok(line) if line.trim().is_empty() => {}
                Ok(line) => bridge.submit(line.trim_end_matches(['\n', '\r'])),
                Err(_) => tracing::warn!("ignoring a line that is not UTF-8"),
            },
            Err(e) => {
                tracing::warn!("cannot read the client's input: {e}");
                break;
            }
        }
    }
    drop(listener);
    if !bridge.is_shut_down() {
        // End of input: the same as `shutdown`, without the reply.
        bridge.shutdown().await;
    }
    drop(bridge);
    let _ = tokio::time::timeout(LAST_WRITE, out.flushed()).await;
    Ok(())
}

/// The writer: everything queued so far, then one flush, then the acknowledgements.
async fn write_lines<W: AsyncWrite + Unpin>(mut rx: mpsc::Receiver<Line>, output: W) {
    let mut out = BufWriter::with_capacity(64 * 1024, output);
    let mut acks = Vec::new();
    while let Some(first) = rx.recv().await {
        let mut next = Some(first);
        let mut failed = false;
        while let Some(line) = next.take() {
            if !line.text.is_empty() {
                let r = async {
                    out.write_all(line.text.as_bytes()).await?;
                    out.write_all(b"\n").await
                };
                if r.await.is_err() {
                    failed = true;
                    break;
                }
            }
            acks.extend(line.written);
            if acks.len() < 64 {
                next = rx.try_recv().ok();
            }
        }
        if failed || out.flush().await.is_err() {
            break;
        }
        for a in acks.drain(..) {
            let _ = a.send(());
        }
    }
}

// ---------------------------------------------------------------------------------------
// app.event
// ---------------------------------------------------------------------------------------

/// What reaches the forwarder besides the host's own events.
pub(crate) enum Ctl {
    /// An event the bridge itself raises (`open_failed`, a status after `session.seen`).
    Event(AppEvent),
    /// Send every event raised so far, then answer: a reply waits for this, so the events a
    /// request caused reach the client before its reply.
    Barrier(oneshot::Sender<()>),
}

/// The forwarder's handle.
#[derive(Clone)]
pub(crate) struct Events {
    ctl: mpsc::UnboundedSender<Ctl>,
    bus: broadcast::Sender<AppEvent>,
}

impl Events {
    pub fn raise(&self, e: AppEvent) {
        let _ = self.ctl.send(Ctl::Event(e));
    }

    /// Resolves once every event raised so far was queued for the client.
    pub async fn barrier(&self) {
        let (tx, rx) = oneshot::channel();
        if self.ctl.send(Ctl::Barrier(tx)).is_ok() {
            let _ = rx.await;
        }
    }

    /// Every event the host raises, `job` events included, for modules that need them.
    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.bus.subscribe()
    }
}

/// A background session's status, its words and its live sub-agents, held for its slot.
type HeldStatus = (SessionStatus, Option<String>, u32);

/// Start the forwarder: host events become `app.event` lines; `job` events go only to
/// subscribers (jobs have their own notification); status changes of sessions that are not
/// attached are sent at most every [`BACKGROUND_STATUS_INTERVAL`], the latest one winning.
pub(crate) fn forward(
    host: mpsc::UnboundedReceiver<AppEvent>,
    out: Out,
    views: Arc<Views>,
) -> Events {
    let (ctl, ctl_rx) = mpsc::unbounded_channel();
    let (bus, _) = broadcast::channel(256);
    let f = Forwarder {
        out,
        views,
        bus: bus.clone(),
        queue: VecDeque::new(),
        held: HashMap::new(),
        last: HashMap::new(),
        barriers: Vec::new(),
    };
    tokio::spawn(f.run(host, ctl_rx));
    Events { ctl, bus }
}

struct Forwarder {
    out: Out,
    views: Arc<Views>,
    bus: broadcast::Sender<AppEvent>,
    /// Ready to send, in order.
    queue: VecDeque<AppEvent>,
    /// Background statuses waiting for their slot: the status and when it may go.
    held: HashMap<SessionId, (HeldStatus, Instant)>,
    /// When each session's status was last sent.
    last: HashMap<SessionId, Instant>,
    barriers: Vec<oneshot::Sender<()>>,
}

impl Forwarder {
    async fn run(
        mut self,
        mut host: mpsc::UnboundedReceiver<AppEvent>,
        mut ctl: mpsc::UnboundedReceiver<Ctl>,
    ) {
        let mut reserve: Option<crate::stdio::Reserve> = None;
        let mut host_open = true;
        loop {
            if self.queue.is_empty() {
                for b in self.barriers.drain(..) {
                    let _ = b.send(());
                }
            } else if reserve.is_none() {
                reserve = Some(self.out.reserve());
            }
            let due = self.held.values().map(|(_, at)| *at).min();
            tokio::select! {
                biased;
                permit = async { reserve.as_mut().expect("reserving").await }, if reserve.is_some() => {
                    reserve = None;
                    let Some(permit) = permit else { return };
                    if let Some(e) = self.queue.pop_front() {
                        let n = match e {
                            // A request from another process goes to the app on its own.
                            AppEvent::External(r) => Notification::HostExternal(r),
                            e => Notification::AppEvent(e),
                        };
                        drop(permit.send(n.to_line()));
                    }
                }
                c = ctl.recv() => match c {
                    Some(Ctl::Event(e)) => self.take(e),
                    Some(Ctl::Barrier(done)) => {
                        while let Ok(e) = host.try_recv() {
                            self.take(e);
                        }
                        self.barriers.push(done);
                    }
                    None => return,
                },
                e = host.recv(), if host_open => match e {
                    Some(e) => self.take(e),
                    None => host_open = false,
                },
                _ = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                    self.release(Instant::now());
                }
            }
        }
    }

    fn take(&mut self, e: AppEvent) {
        let _ = self.bus.send(e.clone());
        match &e {
            // Jobs report as `job.event` (package R2), never as `app.event`.
            AppEvent::Job { .. } => {}
            AppEvent::Status {
                id,
                status,
                detail,
                agents,
            } => {
                let now = Instant::now();
                let free = self
                    .last
                    .get(id)
                    .is_none_or(|t| now >= *t + BACKGROUND_STATUS_INTERVAL);
                if self.views.is_attached(id) || (free && !self.held.contains_key(id)) {
                    self.held.remove(id);
                    self.last.insert(id.clone(), now);
                    self.queue.push_back(e);
                } else {
                    let at = self
                        .last
                        .get(id)
                        .map_or(now, |t| *t + BACKGROUND_STATUS_INTERVAL);
                    self.held
                        .insert(id.clone(), ((*status, detail.clone(), *agents), at));
                }
            }
            AppEvent::SessionClosed { id } => {
                self.held.remove(id);
                self.last.remove(id);
                self.queue.push_back(e);
            }
            _ => self.queue.push_back(e),
        }
    }

    fn release(&mut self, now: Instant) {
        let due: Vec<SessionId> = self
            .held
            .iter()
            .filter(|(_, (_, at))| *at <= now)
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            if let Some(((status, detail, agents), _)) = self.held.remove(&id) {
                self.last.insert(id.clone(), now);
                self.queue.push_back(AppEvent::Status {
                    id,
                    status,
                    detail,
                    agents,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_core::config::Paths;
    use low_core::host::HostConfig;
    use low_core::ipc::{self, IpcMsg};

    /// `low app PATH` while the Mac app runs: its host answers on the app socket, knows the
    /// folder as a project and tells the app with `host.external`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_host_listens_for_other_processes_and_tells_the_app() {
        let home = std::env::temp_dir().join(format!("low-bx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("project")).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let mut host = HostConfig::new(paths.clone());
        host.key_store = Some(Arc::new(low_core::secrets::MemoryKeyStore::new()));
        let (tx, mut rx) = mpsc::channel(64);
        let bridge = Bridge::start(BridgeConfig { host, mock: None }, tx);
        let listener = listen_for_others(&bridge).await.expect("it listens");

        let folder = low_types::fs::canonicalize(home.join("project")).unwrap();
        let open = IpcMsg::open(Some(folder.clone()), None, Some("tiny".into()));
        let reply = ipc::send(&paths, &open).await.unwrap();
        assert!(reply.ok);
        assert_eq!(reply.app, "LOW.app");
        assert!(bridge.host().projects().iter().any(|p| p.path == folder));
        let line = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let l = rx.recv().await.expect("a line");
                if l.contains("host.external") {
                    return l;
                }
            }
        })
        .await
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["params"]["kind"], "open");
        assert_eq!(v["params"]["project"], folder.display().to_string());
        assert_eq!(v["params"]["owned_server"], "tiny");

        // A folder that is not there is refused, and the app hears nothing of it.
        let gone = IpcMsg::open(Some(home.join("gone")), None, None);
        assert!(!ipc::send(&paths, &gone).await.unwrap().ok);
        drop(listener);
        bridge.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }
}
