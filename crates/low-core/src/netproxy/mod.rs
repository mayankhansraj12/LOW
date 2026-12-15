//! The sandbox's network allowlist (plan-windows-shell 2.5): one proxy per session, made
//! at its first sandboxed command with `[sandbox] network = "allowlist"`.
//!
//! - **Where.** A tokio listener on `127.0.0.1:<port>` in LOW's runtime, and on Linux a
//!   Unix socket that bubblewrap's relay ([`crate::sandbox`]'s `netshim`) forwards to. It
//!   starts at the first sandboxed command ([`Proxy::start`]); until then nothing listens,
//!   and while it waits it wakes nothing. It goes with the session.
//! - **Protocols.** One port speaks both, told apart by the first byte: HTTP (`CONNECT`,
//!   and plain `http://` requests forwarded with `Connection: close`) and SOCKS5 with names
//!   (`socks5h`).
//! - **Decisions by name only.** No TLS interception: an entry ([`rules`]) covers a domain
//!   and its subdomains on ports 80 and 443. After a name is allowed the proxy resolves it
//!   itself and refuses loopback, private and link-local addresses ([`rules::public`])
//!   unless the entry was that address. A `CONNECT` to port 443 must start with a TLS hello
//!   naming the same host.
//! - **A new domain** while a foreground command runs ([`Proxy::foreground`]) is held for
//!   up to 30 s while the engine asks the user ([`DomainAsk`]); otherwise, or without an
//!   answer, it is refused: `403` with `X-LOW-Blocked` (or SOCKS's "not allowed").
//!
//! A server that hosts many sites (a CDN) can pass data to any of them: the allowlist
//! decides which names a command may connect to, not what the server does with the data.

mod http;
#[doc(hidden)]
pub use http::client_hello;
pub mod rules;
pub mod sets;
mod socks;

use rules::{Entry, Host, Rules};
use std::collections::HashMap;
use std::ffi::OsString;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};

/// How long a new domain's connection waits for the user's answer.
pub const HOLD: Duration = Duration::from_secs(30);

/// How long a name's lookup, a connection to the server, or a client's request may take.
const STEP: Duration = Duration::from_secs(15);

/// A sandboxed command tried to reach a domain the allowlist does not hold; the
/// connection waits (up to 30 s) for the user's answer.
#[derive(Debug)]
pub struct DomainAsk {
    /// `registry.npmjs.org`, or `host:port` for a port other than 80 and 443.
    pub domain: String,
    /// The foreground `bash` call that asks.
    pub call: String,
    /// The call as the card shows it: `bash npm install`.
    pub title: String,
    pub reply: oneshot::Sender<DomainAnswer>,
}

/// The user's answer to a [`DomainAsk`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainAnswer {
    /// For this command.
    Once,
    /// For the rest of the session (logged, so a resumed session allows it again).
    Session,
    Deny,
}

/// Where a started proxy listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// On 127.0.0.1.
    pub port: u16,
    /// The Unix socket bubblewrap's relay forwards to (Linux).
    pub socket: Option<PathBuf>,
}

/// The session's proxy.
pub struct Proxy {
    shared: Arc<Shared>,
    asks: Mutex<Option<mpsc::UnboundedReceiver<DomainAsk>>>,
    running: Mutex<Option<Running>>,
    socket_dir: Option<PathBuf>,
}

impl std::fmt::Debug for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proxy")
            .field("rules", &self.shared.rules.entries().len())
            .field("endpoint", &self.endpoint())
            .finish()
    }
}

impl Default for Proxy {
    fn default() -> Self {
        Proxy::new()
    }
}

/// The listeners of a started proxy; dropping it stops them and removes the socket.
struct Running {
    endpoint: Endpoint,
    tasks: Vec<tokio::task::AbortHandle>,
}

impl Drop for Running {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        if let Some(s) = &self.endpoint.socket {
            let _ = std::fs::remove_file(s);
        }
    }
}

impl Proxy {
    /// A proxy that allows nothing and never asks: the session is not in allowlist mode.
    pub fn new() -> Proxy {
        Proxy::build(Rules::default(), false)
    }

    /// The allowlist of `rules`; new domains are asked about ([`Proxy::take_asks`]).
    pub fn allowlist(rules: Rules) -> Proxy {
        Proxy::build(rules, true)
    }

    /// The allowlist of `[sandbox] allow_sets` and `allow_domains`. Entries that do not
    /// read are left out (and logged).
    pub fn for_config(cfg: &crate::config::SandboxConfig) -> Proxy {
        let (rules, unknown) = Rules::new(&cfg.allow_sets, &cfg.allow_domains);
        if !unknown.is_empty() {
            tracing::warn!(
                ?unknown,
                "[sandbox] allowlist entries LOW does not understand"
            );
        }
        Proxy::allowlist(rules)
    }

    fn build(rules: Rules, asks: bool) -> Proxy {
        let (tx, rx) = if asks {
            let (tx, rx) = mpsc::unbounded_channel();
            (Some(tx), Some(rx))
        } else {
            (None, None)
        };
        Proxy {
            shared: Arc::new(Shared {
                rules,
                asks: tx,
                state: Mutex::new(State::default()),
                hold_ms: AtomicU64::new(HOLD.as_millis() as u64),
            }),
            asks: Mutex::new(rx),
            running: Mutex::new(None),
            socket_dir: None,
        }
    }

    /// Also listen on a Unix socket in `dir` once started (bubblewrap's relay).
    pub fn with_socket_dir(mut self, dir: PathBuf) -> Proxy {
        self.socket_dir = Some(dir);
        self
    }

    /// How long a new domain waits for an answer (tests).
    pub fn set_hold(&self, d: Duration) {
        self.shared
            .hold_ms
            .store(d.as_millis() as u64, Ordering::SeqCst);
    }

    /// The asks the engine answers, taken once; `None` when nothing will ask (no
    /// allowlist).
    pub fn take_asks(&self) -> Option<mpsc::UnboundedReceiver<DomainAsk>> {
        self.asks.lock().unwrap().take()
    }

    /// Allow `domain` (`registry.npmjs.org`, `host:8443`) for the rest of the session: an
    /// answer, or a resumed session's log.
    pub fn allow_session(&self, domain: &str) {
        if let Some(e) = Entry::parse(domain) {
            let mut st = self.shared.state.lock().unwrap();
            if !st.session.contains(&e) {
                st.session.push(e);
            }
        }
    }

    /// The domains allowed for this session so far, as logged.
    pub fn session_domains(&self) -> Vec<String> {
        let st = self.shared.state.lock().unwrap();
        st.session.iter().map(Entry::text).collect()
    }

    /// Where it listens, once started.
    pub fn endpoint(&self) -> Option<Endpoint> {
        self.running
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| r.endpoint.clone())
    }

    /// Start listening, once: on 127.0.0.1 and (with a socket folder) on a Unix socket.
    /// Called at the session's first sandboxed command, in LOW's runtime.
    pub fn start(&self) -> std::io::Result<Endpoint> {
        let mut running = self.running.lock().unwrap();
        if let Some(r) = running.as_ref() {
            return Ok(r.endpoint.clone());
        }
        let handle = tokio::runtime::Handle::try_current()
            .map_err(|_| std::io::Error::other("the proxy needs LOW's runtime"))?;
        let _in = handle.enter();
        let std_l = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        std_l.set_nonblocking(true)?;
        let port = std_l.local_addr()?.port();
        let tcp = tokio::net::TcpListener::from_std(std_l)?;
        let shared = self.shared.clone();
        // The unix socket's accept task joins them on unix only.
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut tasks = vec![
            handle
                .spawn(async move {
                    loop {
                        match tcp.accept().await {
                            Ok((s, _)) => {
                                tokio::spawn(serve(shared.clone(), s));
                            }
                            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                        }
                    }
                })
                .abort_handle(),
        ];
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut socket = None;
        #[cfg(unix)]
        if let Some(dir) = &self.socket_dir {
            let path = socket_path(dir);
            let _ = std::fs::remove_file(&path);
            let l = tokio::net::UnixListener::bind(&path)?;
            let shared = self.shared.clone();
            tasks.push(
                handle
                    .spawn(async move {
                        loop {
                            match l.accept().await {
                                Ok((s, _)) => {
                                    tokio::spawn(serve(shared.clone(), s));
                                }
                                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                            }
                        }
                    })
                    .abort_handle(),
            );
            socket = Some(path);
        }
        let endpoint = Endpoint { port, socket };
        *running = Some(Running {
            endpoint: endpoint.clone(),
            tasks,
        });
        Ok(endpoint)
    }

    /// A foreground command runs: while the guard lives, a new domain is asked about on
    /// its behalf (`call`, shown as `title`), and "Allow once" lasts as long as it does.
    pub fn foreground(&self, call: &str, title: &str) -> Foreground {
        let mut st = self.shared.state.lock().unwrap();
        st.next_fg += 1;
        let id = st.next_fg;
        st.fgs.push(Fg {
            id,
            call: call.to_string(),
            title: title.to_string(),
            once: Vec::new(),
            denied: Vec::new(),
            blocked: Vec::new(),
        });
        Foreground {
            shared: self.shared.clone(),
            id,
        }
    }

    /// What was refused while no foreground command ran (background commands), taken.
    pub fn take_blocked(&self) -> Vec<String> {
        std::mem::take(&mut self.shared.state.lock().unwrap().blocked)
    }
}

/// A Unix socket path short enough for `sun_path` (104 bytes on macOS, 108 on Linux):
/// in `dir`, or the temporary folder when `dir` is too deep.
#[cfg(unix)]
fn socket_path(dir: &std::path::Path) -> PathBuf {
    let name = format!(
        "low-proxy-{}-{:08x}.sock",
        std::process::id(),
        fastrand::u32(..)
    );
    let _ = std::fs::create_dir_all(dir);
    let p = dir.join(&name);
    if p.as_os_str().len() < 100 {
        p
    } else {
        std::env::temp_dir().join(name)
    }
}

/// While it lives, a foreground command's new domains are asked about.
pub struct Foreground {
    shared: Arc<Shared>,
    id: u64,
}

impl Foreground {
    /// What the allowlist refused for this command, in order.
    pub fn blocked(&self) -> Vec<String> {
        let st = self.shared.state.lock().unwrap();
        st.fgs
            .iter()
            .find(|f| f.id == self.id)
            .map(|f| f.blocked.clone())
            .unwrap_or_default()
    }

    /// The line the command's result ends with when something was refused:
    /// "[sandbox] The allowlist blocked: registry.npmjs.org, objects.githubusercontent.com."
    pub fn note(&self) -> Option<String> {
        let b = self.blocked();
        (!b.is_empty()).then(|| blocked_note(&b))
    }
}

/// "[sandbox] The allowlist blocked: a, b."
pub fn blocked_note(domains: &[String]) -> String {
    format!("[sandbox] The allowlist blocked: {}.", domains.join(", "))
}

impl Drop for Foreground {
    fn drop(&mut self) {
        if let Ok(mut st) = self.shared.state.lock() {
            st.fgs.retain(|f| f.id != self.id);
        }
    }
}

/// The variables sandboxed commands get in allowlist mode, for the proxy on `port`:
/// `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` (`socks5h://`, so names are resolved by the
/// proxy) in both cases, an empty `NO_PROXY`, `NODE_USE_ENV_PROXY=1`, and Java's four
/// proxy properties added to `JAVA_TOOL_OPTIONS`.
pub fn env(port: u16) -> Vec<(OsString, OsString)> {
    let http = format!("http://127.0.0.1:{port}");
    let socks = format!("socks5h://127.0.0.1:{port}");
    let mut v: Vec<(OsString, OsString)> = Vec::new();
    for k in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
        v.push((k.into(), http.clone().into()));
    }
    for k in ["ALL_PROXY", "all_proxy"] {
        v.push((k.into(), socks.clone().into()));
    }
    for k in ["NO_PROXY", "no_proxy"] {
        v.push((k.into(), OsString::new()));
    }
    v.push(("NODE_USE_ENV_PROXY".into(), "1".into()));
    let props = format!(
        "-Dhttp.proxyHost=127.0.0.1 -Dhttp.proxyPort={port} -Dhttps.proxyHost=127.0.0.1 -Dhttps.proxyPort={port}"
    );
    let java = match std::env::var("JAVA_TOOL_OPTIONS") {
        Ok(old) if !old.trim().is_empty() => format!("{old} {props}"),
        _ => props,
    };
    v.push(("JAVA_TOOL_OPTIONS".into(), java.into()));
    v
}

// The proxy's side: shared by its listeners and connections.

pub(crate) struct Shared {
    rules: Rules,
    asks: Option<mpsc::UnboundedSender<DomainAsk>>,
    state: Mutex<State>,
    hold_ms: AtomicU64,
}

#[derive(Default)]
struct State {
    /// Allowed for the session.
    session: Vec<Entry>,
    /// The foreground commands running, newest last.
    fgs: Vec<Fg>,
    next_fg: u64,
    /// Refused while no foreground command ran.
    blocked: Vec<String>,
    /// Asks waiting for an answer, by label: later connections wait for the same answer.
    pending: HashMap<String, watch::Receiver<Option<bool>>>,
}

struct Fg {
    id: u64,
    call: String,
    title: String,
    /// "Allow once" for this command.
    once: Vec<Entry>,
    /// Denied (or not answered) for this command: not asked again.
    denied: Vec<String>,
    blocked: Vec<String>,
}

/// Why a connection is refused.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Not on the allowlist, and not allowed when asked.
    NotAllowed,
    /// The name resolves only to an address that is not on the internet.
    Private(IpAddr),
    /// Allowed, but the server could not be reached.
    Unreachable(String),
}

impl Refusal {
    /// The sentence a refused HTTP client is told.
    pub(crate) fn sentence(&self, label: &str) -> String {
        match self {
            Refusal::NotAllowed => format!("[sandbox] The allowlist blocked: {label}."),
            Refusal::Private(ip) => format!(
                "[sandbox] The allowlist blocked: {label} resolves to {ip}, an address on this \
                 computer or its network. To allow it, add the address itself."
            ),
            Refusal::Unreachable(e) => format!("LOW's proxy could not reach {label}: {e}"),
        }
    }
}

impl Shared {
    fn hold(&self) -> Duration {
        Duration::from_millis(self.hold_ms.load(Ordering::SeqCst))
    }

    /// Remember a refusal for the command's result line.
    fn note_blocked(&self, label: &str) {
        let mut st = self.state.lock().unwrap();
        let list = match st.fgs.last_mut() {
            Some(f) => &mut f.blocked,
            None => &mut st.blocked,
        };
        if !list.iter().any(|b| b == label) && list.len() < 64 {
            list.push(label.to_string());
        }
    }

    fn allowed(&self, host: &Host, port: u16) -> bool {
        if self.rules.allows(host, port) {
            return true;
        }
        let st = self.state.lock().unwrap();
        st.session.iter().any(|e| e.covers(host, port))
            || st
                .fgs
                .iter()
                .any(|f| f.once.iter().any(|e| e.covers(host, port)))
    }

    /// The server for `host:port`, connected, when the allowlist lets it through.
    pub(crate) async fn open(&self, host: &Host, port: u16) -> Result<TcpStream, Refusal> {
        let label = rules::label(host, port);
        let r = async {
            if !self.allowed(host, port) && !self.ask(host, port, &label).await {
                return Err(Refusal::NotAllowed);
            }
            let addrs = self.resolve(host, port).await?;
            connect(&addrs).await
        }
        .await;
        match &r {
            Err(Refusal::NotAllowed) | Err(Refusal::Private(_)) => self.note_blocked(&label),
            _ => {}
        }
        r
    }

    /// Ask the user about `host:port` on behalf of the newest foreground command, and wait
    /// for the answer (or join an ask already waiting). `false` at once when no foreground
    /// command runs or nothing listens for asks.
    async fn ask(&self, host: &Host, port: u16, label: &str) -> bool {
        enum Role {
            First(watch::Sender<Option<bool>>, u64, String, String),
            Waiter(watch::Receiver<Option<bool>>),
        }
        let role = {
            let mut st = self.state.lock().unwrap();
            let live = st.pending.get(label).filter(|rx| rx.has_changed().is_ok());
            if let Some(rx) = live {
                Role::Waiter(rx.clone())
            } else {
                let Some(fg) = st.fgs.last() else {
                    return false;
                };
                if self.asks.is_none() || fg.denied.iter().any(|d| d == label) {
                    return false;
                }
                let (id, call, title) = (fg.id, fg.call.clone(), fg.title.clone());
                let (tx, rx) = watch::channel(None);
                st.pending.insert(label.to_string(), rx);
                Role::First(tx, id, call, title)
            }
        };
        let hold = self.hold();
        match role {
            Role::Waiter(mut rx) => {
                match tokio::time::timeout(hold, rx.wait_for(|v| v.is_some())).await {
                    Ok(Ok(v)) => v.unwrap_or(false),
                    _ => false,
                }
            }
            Role::First(tx, fg, call, title) => {
                // Whatever happens to this connection, the ask ends with it.
                struct Done<'a>(&'a Shared, &'a str);
                impl Drop for Done<'_> {
                    fn drop(&mut self) {
                        if let Ok(mut st) = self.0.state.lock() {
                            st.pending.remove(self.1);
                        }
                    }
                }
                let _done = Done(self, label);
                let (rtx, rrx) = oneshot::channel();
                let ask = DomainAsk {
                    domain: label.to_string(),
                    call,
                    title,
                    reply: rtx,
                };
                let sent = self.asks.as_ref().is_some_and(|a| a.send(ask).is_ok());
                let answer = if sent {
                    tokio::time::timeout(hold, rrx)
                        .await
                        .ok()
                        .and_then(Result::ok)
                } else {
                    None
                };
                let ok = self.answer(host, port, label, fg, answer);
                let _ = tx.send(Some(ok));
                ok
            }
        }
    }

    /// Apply the user's answer (`None`: none in time): whether the connection goes on.
    fn answer(
        &self,
        host: &Host,
        port: u16,
        label: &str,
        fg: u64,
        answer: Option<DomainAnswer>,
    ) -> bool {
        let mut st = self.state.lock().unwrap();
        let entry = Entry::granted(host, port);
        match answer {
            Some(DomainAnswer::Session) => {
                if !st.session.contains(&entry) {
                    st.session.push(entry);
                }
                true
            }
            Some(DomainAnswer::Once) => {
                if let Some(f) = st.fgs.iter_mut().find(|f| f.id == fg) {
                    f.once.push(entry);
                }
                true
            }
            Some(DomainAnswer::Deny) | None => {
                if let Some(f) = st.fgs.iter_mut().find(|f| f.id == fg) {
                    f.denied.push(label.to_string());
                }
                false
            }
        }
    }

    /// The addresses to connect to: a pinned name's, an address as it is, or a name's
    /// public addresses (none: refused as private).
    async fn resolve(&self, host: &Host, port: u16) -> Result<Vec<SocketAddr>, Refusal> {
        if let Some(a) = self.rules.pinned(host, port) {
            return Ok(vec![a]);
        }
        let name = match host {
            Host::Addr(ip) => return Ok(vec![SocketAddr::new(*ip, port)]),
            Host::Name(n) => n,
        };
        let found: Vec<SocketAddr> = match tokio::time::timeout(
            STEP,
            tokio::net::lookup_host((name.as_str(), port)),
        )
        .await
        {
            Ok(Ok(it)) => it.collect(),
            Ok(Err(e)) => return Err(Refusal::Unreachable(e.to_string())),
            Err(_) => return Err(Refusal::Unreachable("the name did not resolve".into())),
        };
        let public: Vec<SocketAddr> = found
            .iter()
            .copied()
            .filter(|a| rules::public(a.ip()))
            .collect();
        match (public.is_empty(), found.first()) {
            (false, _) => Ok(public),
            (true, Some(a)) => Err(Refusal::Private(a.ip())),
            (true, None) => Err(Refusal::Unreachable("the name has no address".into())),
        }
    }
}

/// The first of `addrs` that answers.
async fn connect(addrs: &[SocketAddr]) -> Result<TcpStream, Refusal> {
    let mut last = String::from("no address");
    for a in addrs {
        match tokio::time::timeout(STEP, TcpStream::connect(a)).await {
            Ok(Ok(s)) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Ok(Err(e)) => last = e.to_string(),
            Err(_) => last = "timed out".into(),
        }
    }
    Err(Refusal::Unreachable(last))
}

/// One client connection: SOCKS5 when its first byte is 5, HTTP otherwise.
async fn serve<S>(shared: Arc<Shared>, mut s: S)
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let mut first = [0u8; 1];
    match tokio::time::timeout(STEP, s.read(&mut first)).await {
        Ok(Ok(1)) => {}
        _ => return,
    }
    if first[0] == 5 {
        socks::serve(&shared, s).await;
    } else {
        http::serve(&shared, first[0], s).await;
    }
}

/// After the client was told the tunnel is open: for port 443 to a name, the client's
/// first bytes must be a TLS hello naming that host (`pre` holds what it sent already and
/// gets the rest of the hello). `Err` closes the connection.
pub(crate) async fn check_hello<S>(
    shared: &Shared,
    client: &mut S,
    host: &Host,
    port: u16,
    pre: &mut Vec<u8>,
) -> Result<(), ()>
where
    S: AsyncRead + Unpin,
{
    let Host::Name(want) = host else {
        return Ok(());
    };
    if port != 443 {
        return Ok(());
    }
    let read = async {
        // The record header, then the whole record.
        while pre.len() < 5 {
            read_more(client, pre).await?;
        }
        if pre[0] != 0x16 {
            return Err(());
        }
        let len = u16::from_be_bytes([pre[3], pre[4]]) as usize;
        if len > 16_384 + 2048 {
            return Err(());
        }
        while pre.len() < 5 + len {
            read_more(client, pre).await?;
        }
        Ok(http::sni(&pre[..5 + len]))
    };
    let named = match tokio::time::timeout(STEP, read).await {
        Ok(Ok(n)) => n,
        _ => None,
    };
    match named {
        Some(n) if n.trim_end_matches('.').eq_ignore_ascii_case(want) => Ok(()),
        Some(n) => {
            let n = n.to_ascii_lowercase();
            shared.note_blocked(&n);
            tracing::info!(host = %want, hello = %n, "allowlist: a TLS hello named another host");
            Err(())
        }
        None => {
            shared.note_blocked(want);
            Err(())
        }
    }
}

async fn read_more<S: AsyncRead + Unpin>(s: &mut S, buf: &mut Vec<u8>) -> Result<(), ()> {
    let mut chunk = [0u8; 4096];
    match s.read(&mut chunk).await {
        Ok(0) | Err(_) => Err(()),
        Ok(n) => {
            buf.extend_from_slice(&chunk[..n]);
            Ok(())
        }
    }
}

/// Send `pre` to the server, then copy both ways until either side ends.
pub(crate) async fn relay<S>(mut client: S, mut upstream: TcpStream, pre: &[u8])
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if !pre.is_empty() && upstream.write_all(pre).await.is_err() {
        return;
    }
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_names_the_proxy_for_every_kind_of_tool() {
        let v: HashMap<String, String> = env(4100)
            .into_iter()
            .map(|(k, v)| (k.into_string().unwrap(), v.into_string().unwrap()))
            .collect();
        assert_eq!(v["HTTPS_PROXY"], "http://127.0.0.1:4100");
        assert_eq!(v["http_proxy"], "http://127.0.0.1:4100");
        assert_eq!(v["ALL_PROXY"], "socks5h://127.0.0.1:4100");
        assert_eq!(v["NO_PROXY"], "");
        assert_eq!(v["NODE_USE_ENV_PROXY"], "1");
        assert!(v["JAVA_TOOL_OPTIONS"].contains("-Dhttps.proxyPort=4100"));
    }

    #[test]
    fn an_inert_proxy_never_asks_and_never_listens() {
        let p = Proxy::new();
        assert!(p.take_asks().is_none());
        assert!(p.endpoint().is_none());
        let a = Proxy::allowlist(Rules::default());
        assert!(a.take_asks().is_some());
        assert!(a.take_asks().is_none(), "taken once");
    }

    #[test]
    fn session_answers_are_kept_as_logged() {
        let p = Proxy::allowlist(Rules::default());
        p.allow_session("registry.npmjs.org");
        p.allow_session("internal.example.com:8443");
        p.allow_session("registry.npmjs.org");
        p.allow_session("not a domain");
        assert_eq!(
            p.session_domains(),
            ["registry.npmjs.org", "internal.example.com:8443"]
        );
        let h = Host::parse("x.registry.npmjs.org").unwrap();
        assert!(p.shared.allowed(&h, 443));
        assert!(!p.shared.allowed(&h, 8443));
    }

    #[test]
    fn a_foreground_guard_keeps_its_once_answers_and_blocked_list() {
        let p = Proxy::allowlist(Rules::default());
        let host = Host::parse("a.example.com").unwrap();
        let fg = p.foreground("c1", "bash curl");
        assert!(
            p.shared
                .answer(&host, 443, "a.example.com", fg.id, Some(DomainAnswer::Once))
        );
        assert!(p.shared.allowed(&host, 443));
        p.shared.note_blocked("b.example.com");
        assert_eq!(
            fg.note().as_deref(),
            Some("[sandbox] The allowlist blocked: b.example.com.")
        );
        drop(fg);
        assert!(!p.shared.allowed(&host, 443), "once ends with the command");
        p.shared.note_blocked("c.example.com");
        assert_eq!(p.take_blocked(), ["c.example.com"]);
        assert!(p.take_blocked().is_empty());
    }
}
