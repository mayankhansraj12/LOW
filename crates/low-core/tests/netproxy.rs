//! The sandbox's allowlist proxy (plan-windows-shell 2.5), on every OS, against listeners
//! on 127.0.0.1 only: its rules, DNS rebinding refused, the TLS name check, SOCKS5 and
//! HTTP on one port, and a new domain's ask, hold and timeout.

use low_core::netproxy::rules::Rules;
use low_core::netproxy::{DomainAnswer, Proxy, client_hello};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A server on 127.0.0.1 that records what each connection sent first and answers
/// `hello from upstream` after reading it.
struct Upstream {
    addr: SocketAddr,
    seen: Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
    count: Arc<AtomicUsize>,
}

async fn upstream() -> Upstream {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let count = Arc::new(AtomicUsize::new(0));
    let (s2, c2) = (seen.clone(), count.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut c, _)) = l.accept().await else {
                return;
            };
            c2.fetch_add(1, Ordering::SeqCst);
            let seen = s2.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = c.read(&mut buf).await.unwrap_or(0);
                seen.lock().unwrap().push(buf[..n].to_vec());
                let _ = c.write_all(b"hello from upstream").await;
                let _ = c.shutdown().await;
            });
        }
    });
    Upstream { addr, seen, count }
}

/// `CONNECT target` through the proxy: the response head and the open connection.
async fn connect(port: u16, target: impl AsRef<str>) -> (String, TcpStream) {
    let target = target.as_ref();
    let mut c = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    c.write_all(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match c.read(&mut b).await {
            Ok(1) => head.push(b[0]),
            _ => break,
        }
    }
    (String::from_utf8_lossy(&head).into_owned(), c)
}

/// Send `data` and read until the server closes.
async fn exchange(c: &mut TcpStream, data: &[u8]) -> String {
    c.write_all(data).await.unwrap();
    let mut back = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), c.read_to_end(&mut back)).await;
    String::from_utf8_lossy(&back).into_owned()
}

/// A SOCKS5 CONNECT to `name:port`: the reply code, and the connection.
async fn socks(proxy: u16, name: &str, port: u16) -> (u8, TcpStream) {
    let mut c = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    c.write_all(&[5, 1, 0]).await.unwrap();
    let mut greet = [0u8; 2];
    c.read_exact(&mut greet).await.unwrap();
    assert_eq!(greet, [5, 0]);
    let mut req = vec![5, 1, 0, 3, name.len() as u8];
    req.extend_from_slice(name.as_bytes());
    req.extend_from_slice(&port.to_be_bytes());
    c.write_all(&req).await.unwrap();
    let mut reply = [0u8; 10];
    c.read_exact(&mut reply).await.unwrap();
    (reply[1], c)
}

fn started(rules: Rules) -> (Arc<Proxy>, u16) {
    let p = Arc::new(Proxy::allowlist(rules));
    assert!(p.endpoint().is_none(), "nothing listens before the start");
    let port = p.start().unwrap().port;
    assert_eq!(p.start().unwrap().port, port, "started once");
    (p, port)
}

#[tokio::test(flavor = "multi_thread")]
async fn http_and_socks_share_one_port_and_the_rules_decide() {
    let up = upstream().await;
    let mut rules = Rules::default();
    rules.pin("allowed.test", 8080, up.addr);
    let (p, port) = started(rules);

    let (head, mut c) = connect(port, "allowed.test:8080").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(exchange(&mut c, b"ping").await, "hello from upstream");

    let (head, _) = connect(port, "other.test:8080").await;
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");
    assert!(head.contains("X-LOW-Blocked: other.test:8080"), "{head}");
    // The pin is for 8080 only: the same name on 443 is not on the list.
    let (head, _) = connect(port, "allowed.test:443").await;
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");

    let (code, mut c) = socks(port, "allowed.test", 8080).await;
    assert_eq!(code, 0);
    assert_eq!(exchange(&mut c, b"ping").await, "hello from upstream");
    let (code, _) = socks(port, "other.test", 8080).await;
    assert_eq!(code, 2, "SOCKS: connection not allowed by ruleset");

    // With no foreground command nothing is asked; the refusals are kept for the result.
    let blocked = p.take_blocked();
    assert!(
        blocked.contains(&"other.test:8080".to_string()),
        "{blocked:?}"
    );
    assert!(blocked.contains(&"allowed.test".to_string()), "{blocked:?}");
    assert_eq!(up.count.load(Ordering::SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_http_is_forwarded_with_connection_close() {
    let up = upstream().await;
    let mut rules = Rules::default();
    rules.pin("web.test", 80, up.addr);
    let (_p, port) = started(rules);
    let mut c = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let back = exchange(
        &mut c,
        b"GET http://web.test/a?b=1 HTTP/1.1\r\nHost: web.test\r\nProxy-Connection: keep-alive\r\nUser-Agent: t\r\n\r\n",
    )
    .await;
    assert_eq!(back, "hello from upstream");
    let sent = String::from_utf8(up.seen.lock().unwrap()[0].clone()).unwrap();
    assert!(sent.starts_with("GET /a?b=1 HTTP/1.1\r\n"), "{sent}");
    assert!(sent.contains("Host: web.test\r\n") && sent.contains("Connection: close\r\n"));
    assert!(sent.contains("User-Agent: t\r\n"));
    assert!(!sent.to_ascii_lowercase().contains("proxy-connection"));

    let mut c = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let back = exchange(&mut c, b"GET http://elsewhere.test/ HTTP/1.1\r\n\r\n").await;
    assert!(back.starts_with("HTTP/1.1 403"), "{back}");
    assert!(back.contains("[sandbox] The allowlist blocked: elsewhere.test."));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_resolves_to_this_computer_is_refused_unless_the_address_is_allowed() {
    let up = upstream().await;
    let p = up.addr.port();
    let (rules, unknown) = Rules::new(&[], &["localhost".into(), format!("localhost:{p}")]);
    assert!(unknown.is_empty());
    let (_proxy, port) = started(rules);
    // `localhost` is on the list, but it is loopback: rebinding.
    let (head, mut c) = connect(port, &format!("localhost:{p}")).await;
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");
    let body = exchange(&mut c, b"").await;
    assert!(
        body.contains("an address on this computer or its network"),
        "{body}"
    );
    assert_eq!(up.count.load(Ordering::SeqCst), 0);

    // The address itself, allowed, is reached.
    let mut rules = Rules::default();
    assert!(rules.add(&format!("127.0.0.1:{p}")));
    let (_proxy, port) = started(rules);
    let (head, mut c) = connect(port, &format!("127.0.0.1:{p}")).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(exchange(&mut c, b"x").await, "hello from upstream");
    // Another port of that address is not.
    let (head, _) = connect(port, "127.0.0.1:9").await;
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_to_443_must_say_the_same_name_in_its_tls_hello() {
    let up = upstream().await;
    let mut rules = Rules::default();
    rules.pin("tls.test", 443, up.addr);
    let (p, port) = started(rules);

    let (head, mut c) = connect(port, "tls.test:443").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let hello = client_hello(Some("tls.test"));
    assert_eq!(exchange(&mut c, &hello).await, "hello from upstream");
    assert_eq!(
        up.seen.lock().unwrap()[0],
        hello,
        "the hello is passed on whole"
    );

    let fg = p.foreground("c1", "bash curl");
    for (name, sent) in [
        (
            Some("evil.example.com"),
            client_hello(Some("evil.example.com")),
        ),
        (None, client_hello(None)),
        (None, b"GET / HTTP/1.1\r\nHost: tls.test\r\n\r\n".to_vec()),
    ] {
        let (head, mut c) = connect(port, "tls.test:443").await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert_eq!(exchange(&mut c, &sent).await, "", "{name:?}: closed");
    }
    // The proxy connects before the hello comes, but nothing more reaches the server.
    let sent = up.seen.lock().unwrap().clone();
    assert_eq!(
        sent.iter().filter(|s| !s.is_empty()).count(),
        1,
        "nothing reached the server after the first"
    );
    assert_eq!(
        fg.note().as_deref(),
        Some("[sandbox] The allowlist blocked: evil.example.com, tls.test.")
    );

    // SOCKS goes through the same check.
    let (code, mut c) = socks(port, "tls.test", 443).await;
    assert_eq!(code, 0);
    assert_eq!(
        exchange(&mut c, &client_hello(Some("other.test"))).await,
        ""
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_domain_is_held_while_the_user_is_asked() {
    let up = upstream().await;
    let p = up.addr.port();
    let target = format!("127.0.0.1:{p}");
    let (proxy, port) = started(Rules::default());
    let mut asks = proxy.take_asks().expect("the allowlist asks");

    // No foreground command: refused at once, nothing asked.
    let t = Instant::now();
    let (head, _) = connect(port, &target).await;
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");
    assert!(t.elapsed() < Duration::from_secs(5));
    assert!(asks.try_recv().is_err());

    // Allow once: for this command only.
    let fg = proxy.foreground("call-1", "bash curl 127.0.0.1");
    let pending = tokio::spawn(connect(port, target.clone()));
    let ask = tokio::time::timeout(Duration::from_secs(5), asks.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ask.domain, target);
    assert_eq!(
        (ask.call.as_str(), ask.title.as_str()),
        ("call-1", "bash curl 127.0.0.1")
    );
    ask.reply.send(DomainAnswer::Once).unwrap();
    let (head, mut c) = pending.await.unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(exchange(&mut c, b"x").await, "hello from upstream");
    let (head, _) = connect(port, &target).await;
    assert!(
        head.starts_with("HTTP/1.1 200"),
        "allowed again in the same command"
    );
    assert!(asks.try_recv().is_err(), "not asked twice");
    drop(fg);
    let (head, _) = connect(port, &target).await;
    assert!(
        head.starts_with("HTTP/1.1 403"),
        "once ends with the command: {head}"
    );

    // Two connections at once wait for one answer; Deny refuses both and is not asked
    // again during the command.
    let fg = proxy.foreground("call-2", "bash npm install");
    let a = tokio::spawn(connect(port, target.clone()));
    let b = tokio::spawn(connect(port, target.clone()));
    let ask = tokio::time::timeout(Duration::from_secs(5), asks.recv())
        .await
        .unwrap()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(asks.try_recv().is_err(), "one ask for both");
    ask.reply.send(DomainAnswer::Deny).unwrap();
    for h in [a, b] {
        let (head, _) = h.await.unwrap();
        assert!(head.starts_with("HTTP/1.1 403"), "{head}");
    }
    let (head, _) = connect(port, &target).await;
    assert!(head.starts_with("HTTP/1.1 403"));
    assert!(asks.try_recv().is_err(), "denied: not asked again");
    assert_eq!(fg.blocked(), std::slice::from_ref(&target));
    drop(fg);

    // No answer in time: refused after the hold, and not asked again.
    proxy.set_hold(Duration::from_millis(300));
    let fg = proxy.foreground("call-3", "bash curl");
    let t = Instant::now();
    let (head, _) = connect(port, &target).await;
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");
    let waited = t.elapsed();
    assert!(waited >= Duration::from_millis(250), "{waited:?}");
    let unanswered = asks.recv().await.unwrap();
    assert!(unanswered.reply.is_closed(), "the proxy stopped waiting");
    drop(fg);

    // For this session: outlives the command, and is listed as logged.
    let fg = proxy.foreground("call-4", "bash curl");
    proxy.set_hold(Duration::from_secs(30));
    let pending = tokio::spawn(connect(port, target.clone()));
    let ask = asks.recv().await.unwrap();
    ask.reply.send(DomainAnswer::Session).unwrap();
    assert!(pending.await.unwrap().0.starts_with("HTTP/1.1 200"));
    drop(fg);
    let (head, _) = connect(port, &target).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(proxy.session_domains(), std::slice::from_ref(&target));

    // A resumed session's log allows a domain the same way.
    let other = Proxy::allowlist(Rules::default());
    other.allow_session(&target);
    let port2 = other.start().unwrap().port;
    let (head, _) = connect(port2, &target).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_proxy_stops_with_its_session() {
    let (p, port) = started(Rules::default());
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_ok());
    drop(p);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        TcpStream::connect(("127.0.0.1", port)).await.is_err(),
        "nothing listens once the proxy is gone"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn bubblewraps_socket_speaks_the_same() {
    let up = upstream().await;
    let mut rules = Rules::default();
    rules.pin("allowed.test", 8080, up.addr);
    let dir = std::env::temp_dir().join(format!("low-np-{}", fastrand::u32(..)));
    let p = Proxy::allowlist(rules).with_socket_dir(dir.clone());
    let socket = p.start().unwrap().socket.expect("a socket");
    let mut c = tokio::net::UnixStream::connect(&socket).await.unwrap();
    c.write_all(b"CONNECT allowed.test:8080 HTTP/1.1\r\n\r\n")
        .await
        .unwrap();
    let mut buf = vec![0u8; 39];
    c.read_exact(&mut buf).await.unwrap();
    assert!(buf.starts_with(b"HTTP/1.1 200"));
    c.write_all(b"x").await.unwrap();
    let mut back = String::new();
    c.read_to_string(&mut back).await.unwrap();
    assert_eq!(back, "hello from upstream");
    drop(p);
    assert!(!socket.exists(), "the socket goes with the proxy");
    let _ = std::fs::remove_dir_all(&dir);
}
