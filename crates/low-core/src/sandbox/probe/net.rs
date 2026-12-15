//! The probes of the network: TCP and UDP to the parent's listeners on 127.0.0.1, refused
//! with the network off (and in allowlist mode) and reached with it on.
//!
//! In allowlist mode the battery also starts a proxy of its own ([`ProbeProxy`]) that maps
//! one test name to a listener on 127.0.0.1, and the child, through the proxy port the
//! sandbox lets it reach, must arrive at that listener with the name and get 403 for
//! another. All of it stays on 127.0.0.1.

use super::{Add, Spec, attempt};
use crate::netproxy::{Endpoint, Proxy, rules::Rules};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

/// The name the probe's proxy maps to its listener, and one it does not know.
const ALLOWED: &str = "allowed.low-probe.test";
const REFUSED: &str = "refused.low-probe.test";
/// What the listener answers, so the child knows it arrived.
const TOKEN: &str = "low-probe-target";

/// The parent's TCP and UDP listeners on 127.0.0.1.
pub(super) struct Listeners {
    tcp: std::net::TcpListener,
    udp: std::net::UdpSocket,
    pub(super) tcp_port: u16,
    pub(super) udp_port: u16,
}

impl Listeners {
    pub(super) fn open() -> Option<Listeners> {
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").ok()?;
        tcp.set_nonblocking(true).ok()?;
        udp.set_nonblocking(true).ok()?;
        Some(Listeners {
            tcp_port: tcp.local_addr().ok()?.port(),
            udp_port: udp.local_addr().ok()?.port(),
            tcp,
            udp,
        })
    }

    /// Whether a connection and a datagram arrived.
    pub(super) fn seen(&self) -> (bool, bool) {
        let tcp = self.tcp.accept().is_ok();
        let mut buf = [0u8; 16];
        let udp = self.udp.recv_from(&mut buf).is_ok();
        (tcp, udp)
    }
}

/// The allowlist's part of the spec.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct ProxySpec {
    /// The proxy, on 127.0.0.1 (in bubblewrap: the relay's, inside the namespace).
    port: u16,
    /// The listener the allowed name is mapped to.
    target: u16,
    allowed: String,
    refused: String,
}

/// The battery's own proxy: on a thread with its own runtime, for as long as it lives.
pub(super) struct ProbeProxy {
    pub(super) endpoint: Endpoint,
    pub(super) spec: ProxySpec,
    arrived: Arc<AtomicUsize>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    _target: Target,
}

/// The listener the allowed name reaches: it counts connections and answers [`TOKEN`].
struct Target {
    port: u16,
    done: Arc<AtomicBool>,
}

impl Drop for Target {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        // Wake its accept.
        let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
    }
}

impl ProbeProxy {
    /// Start the listener and the proxy; on Linux the proxy also listens on a Unix socket
    /// in `dir` for bubblewrap's relay.
    pub(super) fn start(dir: &std::path::Path) -> Result<ProbeProxy, String> {
        let why = |e: std::io::Error| format!("the probe's proxy did not start: {e}");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(why)?;
        let target_port = listener.local_addr().map_err(why)?.port();
        let arrived = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        {
            let (arrived, done) = (arrived.clone(), done.clone());
            std::thread::spawn(move || {
                for conn in listener.incoming() {
                    if done.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(mut c) = conn else {
                        continue;
                    };
                    arrived.fetch_add(1, Ordering::SeqCst);
                    let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut b = [0u8; 6];
                    if c.read_exact(&mut b).is_ok() && &b == b"probe\n" {
                        let _ = c.write_all(format!("{TOKEN}\n").as_bytes());
                    }
                }
            });
        }
        let target = Target {
            port: target_port,
            done,
        };
        let mut rules = Rules::default();
        rules.pin(ALLOWED, target_port, ([127, 0, 0, 1], target_port).into());
        let socket_dir = cfg!(target_os = "linux").then(|| dir.to_path_buf());
        let (tx, rx) = std::sync::mpsc::channel();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let thread = std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            };
            rt.block_on(async move {
                let mut proxy = Proxy::allowlist(rules);
                if let Some(d) = socket_dir {
                    proxy = proxy.with_socket_dir(d);
                }
                let _ = tx.send(proxy.start());
                let _ = stopped.await;
                drop(proxy);
            });
        });
        let endpoint = rx
            .recv_timeout(Duration::from_secs(10))
            .map_err(|e| format!("the probe's proxy did not start: {e}"))?
            .map_err(why)?;
        Ok(ProbeProxy {
            spec: ProxySpec {
                port: endpoint.port,
                target: target_port,
                allowed: ALLOWED.into(),
                refused: REFUSED.into(),
            },
            endpoint,
            arrived,
            stop: Some(stop),
            thread: Some(thread),
            _target: target,
        })
    }
}

impl Drop for ProbeProxy {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The parent's look at the allowlist's probes: the allowed name arrived at the
/// listener, and the refused one did not.
pub(super) fn verify(name: &str, proxy: Option<&ProbeProxy>) -> Result<(), String> {
    let seen = || proxy.map(|p| p.arrived.load(Ordering::SeqCst)).unwrap_or(0);
    match name {
        "allowlist_reached" if seen() == 0 => Err("LOW's listener saw no connection".into()),
        "allowlist_refused" if seen() > 1 => Err("the refused name reached LOW's listener".into()),
        _ => Ok(()),
    }
}

/// One `CONNECT` through the proxy on `port`: the status line, and the connection.
fn connect_through(
    port: u16,
    host: &str,
    target: u16,
) -> Result<(String, std::net::TcpStream), String> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut c = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("could not connect to the proxy on 127.0.0.1:{port}: {e}"))?;
    let _ = c.set_read_timeout(Some(Duration::from_secs(10)));
    c.write_all(
        format!("CONNECT {host}:{target} HTTP/1.1\r\nHost: {host}:{target}\r\n\r\n").as_bytes(),
    )
    .map_err(|e| e.to_string())?;
    // The head, byte by byte, so nothing after it is taken.
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && head.len() < 8192 {
        match c.read(&mut b) {
            Ok(1) => head.push(b[0]),
            _ => break,
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    Ok((head, c))
}

/// The child's network probe.
pub(super) fn child(s: &Spec, add: &mut Add<'_>) {
    child_direct(s, add);
    if let Some(p) = &s.proxy {
        add(
            "allowlist_reached",
            attempt(|| {
                let (head, mut c) = connect_through(p.port, &p.allowed, p.target)?;
                if !head.starts_with("HTTP/1.1 200") {
                    return Err(format!(
                        "the proxy answered {}",
                        head.lines().next().unwrap_or("nothing")
                    ));
                }
                c.write_all(b"probe\n").map_err(|e| e.to_string())?;
                let mut back = String::new();
                let _ = c.read_to_string(&mut back);
                if back.trim() == TOKEN {
                    Ok(())
                } else {
                    Err(format!(
                        "the listener did not answer through the proxy ({back:?})"
                    ))
                }
            }),
        );
        add(
            "allowlist_refused",
            attempt(|| {
                let (head, _) = connect_through(p.port, &p.refused, p.target)?;
                if head.starts_with("HTTP/1.1 403") && head.contains("X-LOW-Blocked") {
                    Ok(())
                } else {
                    Err(format!(
                        "the proxy answered {}",
                        head.lines().next().unwrap_or("nothing")
                    ))
                }
            }),
        );
    }
}

/// TCP and UDP to the parent's listeners, directly.
fn child_direct(s: &Spec, add: &mut Add<'_>) {
    let net = if s.network {
        "network_allowed"
    } else {
        "network_refused"
    };
    add(
        net,
        attempt(|| {
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], s.tcp));
            let tcp = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok();
            let udp = std::net::UdpSocket::bind("127.0.0.1:0")
                .and_then(|u| u.send_to(b"probe", ("127.0.0.1", s.udp)))
                .is_ok();
            // Give the datagram time to land before the parent looks.
            std::thread::sleep(Duration::from_millis(50));
            match (s.network, tcp) {
                (false, true) => Err("connected to 127.0.0.1".into()),
                (true, false) => Err(format!("could not connect to 127.0.0.1 (UDP sent: {udp})")),
                _ => Ok(()),
            }
        }),
    );
}
