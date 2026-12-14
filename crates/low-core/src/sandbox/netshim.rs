//! bubblewrap's relay for the network allowlist (plan-windows-shell 2.5).
//!
//! Inside bubblewrap the command has an empty network namespace: only its own loopback.
//! LOW starts itself there first, with `LOW_NETSHIM` set: this relay listens on
//! `127.0.0.1:<port>` inside the namespace, forwards each connection to the proxy's Unix
//! socket (which the namespace cannot open a network to, but the file system reaches),
//! and runs the command as its child, ending with its exit code. It uses plain blocking
//! threads, no runtime. A program that ignores the proxy variables finds no network at
//! all: there is no route out of the namespace but this one.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The variable that makes LOW the relay.
pub(crate) const ENV: &str = "LOW_NETSHIM";

/// What the relay is to do.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Spec {
    /// Listen on 127.0.0.1 here, inside the namespace.
    pub port: u16,
    /// The proxy's Unix socket.
    pub socket: PathBuf,
    /// The command: program and arguments.
    pub argv: Vec<String>,
}

/// When this process is the relay: run it and give the command's exit code.
pub(crate) fn child() -> Option<i32> {
    let raw = std::env::var(ENV).ok()?;
    let Ok(spec) = serde_json::from_str::<Spec>(&raw) else {
        eprintln!("low: the allowlist's relay got a spec it does not read");
        return Some(125);
    };
    Some(run(&spec))
}

#[cfg(unix)]
fn run(spec: &Spec) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    let listener = match std::net::TcpListener::bind(("127.0.0.1", spec.port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!(
                "low: the allowlist's relay cannot listen on 127.0.0.1:{}: {e}",
                spec.port
            );
            return 125;
        }
    };
    let socket = spec.socket.clone();
    std::thread::spawn(move || relay(listener, socket));
    let Some((program, args)) = spec.argv.split_first() else {
        return 125;
    };
    let status = std::process::Command::new(program)
        .args(args)
        .env_remove(ENV)
        .status();
    match status {
        Ok(s) => s.code().unwrap_or_else(|| 128 + s.signal().unwrap_or(0)),
        Err(e) => {
            eprintln!("low: cannot start {program}: {e}");
            127
        }
    }
}

#[cfg(not(unix))]
fn run(_spec: &Spec) -> i32 {
    eprintln!("low: the allowlist's relay runs only inside bubblewrap");
    125
}

/// Forward every connection on `listener` to the Unix socket at `socket`, each in its own
/// pair of threads, until the process ends.
#[cfg(unix)]
pub(crate) fn relay(listener: std::net::TcpListener, socket: PathBuf) {
    use std::os::unix::net::UnixStream;
    for conn in listener.incoming() {
        let Ok(tcp) = conn else {
            continue;
        };
        let socket = socket.clone();
        std::thread::spawn(move || {
            let Ok(unix) = UnixStream::connect(&socket) else {
                return;
            };
            let (Ok(tcp2), Ok(unix2)) = (tcp.try_clone(), unix.try_clone()) else {
                return;
            };
            let up = std::thread::spawn(move || {
                let (mut from, mut to) = (tcp, unix);
                let _ = std::io::copy(&mut from, &mut to);
                let _ = to.shutdown(std::net::Shutdown::Write);
            });
            let (mut from, mut to) = (unix2, tcp2);
            let _ = std::io::copy(&mut from, &mut to);
            let _ = to.shutdown(std::net::Shutdown::Write);
            let _ = up.join();
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn the_relay_carries_both_ways_to_the_socket() {
        let dir = std::env::temp_dir().join(format!("low-shim-{}", fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.sock");
        let unix = std::os::unix::net::UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            for c in unix.incoming() {
                let mut c = c.unwrap();
                let mut buf = [0u8; 5];
                c.read_exact(&mut buf).unwrap();
                c.write_all(&buf.map(|b| b.to_ascii_uppercase())).unwrap();
            }
        });
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = tcp.local_addr().unwrap().port();
        let p = path.clone();
        std::thread::spawn(move || relay(tcp, p));
        for _ in 0..2 {
            let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            c.write_all(b"hello").unwrap();
            let mut back = String::new();
            c.read_to_string(&mut back).unwrap();
            assert_eq!(back, "HELLO");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_relay_ends_with_the_commands_exit_code() {
        let spec = Spec {
            port: 0,
            socket: "/nonexistent".into(),
            argv: ["/bin/sh", "-c", "exit 3"].map(String::from).to_vec(),
        };
        assert_eq!(run(&spec), 3);
        let spec = Spec {
            argv: vec!["/nonexistent/program".into()],
            ..spec
        };
        assert_eq!(run(&spec), 127);
    }
}
