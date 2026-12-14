//! The probes of the network: TCP and UDP to the parent's listeners on 127.0.0.1, refused
//! with the network off and reached with it on. Lane K2 adds the allowlist's.

use super::{Add, Spec, attempt};
use std::time::Duration;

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

/// The child's network probe.
pub(super) fn child(s: &Spec, add: &mut Add<'_>) {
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
