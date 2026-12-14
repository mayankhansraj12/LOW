//! The proxy's HTTP side: `CONNECT host:port` tunnels, and plain `http://` requests
//! forwarded to the server with `Connection: close` (one request per connection). Also the
//! TLS hello's server name, which a tunnel to port 443 must agree with.

use super::rules::{self, Host};
use super::{Refusal, Shared};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The most a request's head may be.
const MAX_HEAD: usize = 64 * 1024;

pub(super) async fn serve<S>(shared: &Shared, first: u8, mut s: S)
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let Some((head, rest)) = read_head(&mut s, first).await else {
        return;
    };
    let text = String::from_utf8_lossy(&head).into_owned();
    let mut lines = text.split("\r\n");
    let parts: Vec<&str> = lines
        .next()
        .unwrap_or("")
        .split_ascii_whitespace()
        .collect();
    let [method, target, version] = parts[..] else {
        return status(
            &mut s,
            400,
            "Bad Request",
            None,
            "LOW's proxy did not understand the request.",
        )
        .await;
    };
    if method.eq_ignore_ascii_case("CONNECT") {
        let Some((host, Some(port))) = rules::split_host_port(target) else {
            return status(&mut s, 400, "Bad Request", None, "CONNECT needs host:port.").await;
        };
        let label = rules::label(&host, port);
        let upstream = match shared.open(&host, port).await {
            Ok(u) => u,
            Err(r) => return refuse(&mut s, &r, &label).await,
        };
        if s.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .await
            .is_err()
        {
            return;
        }
        let mut pre = rest;
        if super::check_hello(shared, &mut s, &host, port, &mut pre)
            .await
            .is_err()
        {
            return;
        }
        super::relay(s, upstream, &pre).await;
        return;
    }
    // A plain request names its server: `GET http://host[:port]/path HTTP/1.1`.
    let Some(after) = strip_prefix_ci(target, "http://") else {
        return status(
            &mut s,
            400,
            "Bad Request",
            None,
            "LOW's proxy takes CONNECT and http:// requests.",
        )
        .await;
    };
    let cut = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (authority, path) = after.split_at(cut);
    let path = match path {
        "" => "/".to_string(),
        p if p.starts_with('/') => p.to_string(),
        p => format!("/{p}"),
    };
    let parsed = (!authority.contains('@'))
        .then(|| rules::split_host_port(authority))
        .flatten();
    let Some((host, port)) = parsed else {
        return status(
            &mut s,
            400,
            "Bad Request",
            None,
            "The request's server does not read.",
        )
        .await;
    };
    let port = port.unwrap_or(80);
    let label = rules::label(&host, port);
    let mut upstream = match shared.open(&host, port).await {
        Ok(u) => u,
        Err(r) => return refuse(&mut s, &r, &label).await,
    };
    let mut out = format!("{method} {path} {version}\r\n");
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let name = line.split(':').next().unwrap_or("").trim();
        if [
            "host",
            "connection",
            "proxy-connection",
            "proxy-authorization",
            "keep-alive",
        ]
        .iter()
        .any(|h| name.eq_ignore_ascii_case(h))
        {
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str(&format!("Host: {authority}\r\nConnection: close\r\n\r\n"));
    if upstream.write_all(out.as_bytes()).await.is_err() {
        return;
    }
    super::relay(s, upstream, &rest).await;
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

/// The request's head (through the empty line) and what came after it.
async fn read_head<S: AsyncRead + Unpin>(s: &mut S, first: u8) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut buf = vec![first];
    let read = async {
        loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let rest = buf.split_off(i + 4);
                return Some((std::mem::take(&mut buf), rest));
            }
            if buf.len() > MAX_HEAD {
                return None;
            }
            let mut chunk = [0u8; 4096];
            match s.read(&mut chunk).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
    };
    tokio::time::timeout(super::STEP, read).await.ok().flatten()
}

/// A refusal as an HTTP answer: 403 with `X-LOW-Blocked` for the allowlist's, 502 when the
/// server could not be reached.
async fn refuse<S: AsyncWrite + Unpin>(s: &mut S, r: &Refusal, label: &str) {
    let text = r.sentence(label);
    match r {
        Refusal::Unreachable(_) => status(s, 502, "Bad Gateway", None, &text).await,
        _ => status(s, 403, "Forbidden", Some(label), &text).await,
    }
}

async fn status<S: AsyncWrite + Unpin>(
    s: &mut S,
    code: u16,
    reason: &str,
    blocked: Option<&str>,
    body: &str,
) {
    let body = format!("{body}\n");
    let mut head = format!("HTTP/1.1 {code} {reason}\r\n");
    if let Some(b) = blocked {
        head.push_str(&format!("X-LOW-Blocked: {b}\r\n"));
    }
    head.push_str(&format!(
        "Content-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    let _ = s.write_all(head.as_bytes()).await;
    let _ = s.write_all(body.as_bytes()).await;
    let _ = s.shutdown().await;
}

/// The server name of a TLS ClientHello record (`record` is the whole first record);
/// `None` when it is not a ClientHello or names no host.
pub(super) fn sni(record: &[u8]) -> Option<String> {
    let mut r = Reader(record);
    if r.u8()? != 0x16 {
        return None;
    }
    r.take(2)?;
    let len = r.u16()? as usize;
    let mut r = Reader(r.take(len)?);
    if r.u8()? != 0x01 {
        return None;
    }
    let hlen = r.u24()? as usize;
    // A hello split over records is cut short here; its extensions come first enough in
    // practice, and a missing name refuses the tunnel.
    let body = r.take(hlen.min(r.0.len()))?;
    let mut r = Reader(body);
    r.take(2 + 32)?;
    let sid = r.u8()? as usize;
    r.take(sid)?;
    let suites = r.u16()? as usize;
    r.take(suites)?;
    let comp = r.u8()? as usize;
    r.take(comp)?;
    let ext_len = r.u16()? as usize;
    let mut exts = Reader(r.take(ext_len.min(r.0.len()))?);
    while !exts.0.is_empty() {
        let ty = exts.u16()?;
        let n = exts.u16()? as usize;
        let data = exts.take(n)?;
        if ty != 0 {
            continue;
        }
        let mut d = Reader(data);
        let list = d.u16()? as usize;
        let mut l = Reader(d.take(list)?);
        while !l.0.is_empty() {
            let kind = l.u8()?;
            let n = l.u16()? as usize;
            let name = l.take(n)?;
            if kind == 0 {
                let name = std::str::from_utf8(name).ok()?;
                return Host::parse(name).and_then(|h| match h {
                    Host::Name(n) => Some(n),
                    Host::Addr(_) => None,
                });
            }
        }
    }
    None
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
    fn u24(&mut self) -> Option<u32> {
        self.take(3)
            .map(|b| u32::from_be_bytes([0, b[0], b[1], b[2]]))
    }
}

/// A minimal TLS 1.2/1.3 ClientHello record naming `name` (or none), for tests.
#[doc(hidden)]
pub fn client_hello(name: Option<&str>) -> Vec<u8> {
    let mut ext = Vec::new();
    if let Some(n) = name {
        let n = n.as_bytes();
        let mut entry = vec![0u8];
        entry.extend_from_slice(&(n.len() as u16).to_be_bytes());
        entry.extend_from_slice(n);
        let mut data = (entry.len() as u16).to_be_bytes().to_vec();
        data.extend_from_slice(&entry);
        ext.extend_from_slice(&0u16.to_be_bytes());
        ext.extend_from_slice(&(data.len() as u16).to_be_bytes());
        ext.extend_from_slice(&data);
    }
    // Supported versions: TLS 1.3.
    ext.extend_from_slice(&[0x00, 0x2b, 0x00, 0x03, 0x02, 0x03, 0x04]);
    let mut body = vec![0x03, 0x03];
    body.extend_from_slice(&[7u8; 32]);
    body.push(0);
    body.extend_from_slice(&[0x00, 0x02, 0x13, 0x01]);
    body.extend_from_slice(&[0x01, 0x00]);
    body.extend_from_slice(&(ext.len() as u16).to_be_bytes());
    body.extend_from_slice(&ext);
    let mut hs = vec![0x01];
    hs.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    hs.extend_from_slice(&body);
    let mut rec = vec![0x16, 0x03, 0x01];
    rec.extend_from_slice(&(hs.len() as u16).to_be_bytes());
    rec.extend_from_slice(&hs);
    rec
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hello_names_its_server() {
        assert_eq!(
            sni(&client_hello(Some("Registry.npmjs.org"))).as_deref(),
            Some("registry.npmjs.org")
        );
        assert_eq!(sni(&client_hello(None)), None);
        assert_eq!(sni(b"GET / HTTP/1.1\r\n\r\n"), None);
        let mut cut = client_hello(Some("a.example.com"));
        cut.truncate(20);
        assert_eq!(sni(&cut), None);
    }

    #[test]
    fn absolute_urls_lose_their_scheme_case_blind() {
        assert_eq!(
            strip_prefix_ci("HTTP://a.com/x", "http://"),
            Some("a.com/x")
        );
        assert_eq!(strip_prefix_ci("https://a.com", "http://"), None);
        assert_eq!(strip_prefix_ci("ht", "http://"), None);
    }
}
