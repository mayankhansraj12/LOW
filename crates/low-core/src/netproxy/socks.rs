//! The proxy's SOCKS5 side (RFC 1928): `CONNECT` only, to a name (`socks5h`) or an
//! address, with no authentication or any user name and password (RFC 1929; not checked:
//! the port is on 127.0.0.1 and the allowlist decides).

use super::Shared;
use super::rules::Host;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Reply codes.
const OK: u8 = 0;
const NOT_ALLOWED: u8 = 2;
const HOST_UNREACHABLE: u8 = 4;
const COMMAND: u8 = 7;
const ADDRESS_TYPE: u8 = 8;

/// The rest of a SOCKS5 connection, its version byte read.
pub(super) async fn serve<S>(shared: &Shared, mut s: S)
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let Ok(Some(target)) = tokio::time::timeout(super::STEP, request(&mut s)).await else {
        return;
    };
    let (host, port) = match target {
        Ok(t) => t,
        Err(code) => return reply(&mut s, code).await,
    };
    let upstream = match shared.open(&host, port).await {
        Ok(u) => u,
        Err(super::Refusal::Unreachable(_)) => return reply(&mut s, HOST_UNREACHABLE).await,
        Err(_) => return reply(&mut s, NOT_ALLOWED).await,
    };
    reply(&mut s, OK).await;
    let mut pre = Vec::new();
    if super::check_hello(shared, &mut s, &host, port, &mut pre)
        .await
        .is_err()
    {
        return;
    }
    super::relay(s, upstream, &pre).await;
}

/// The greeting and the request: the target, or the reply code that refuses it; `None`
/// when the client broke off or spoke something else.
async fn request<S>(s: &mut S) -> Option<Result<(Host, u16), u8>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let n = s.read_u8().await.ok()? as usize;
    let mut methods = vec![0u8; n];
    s.read_exact(&mut methods).await.ok()?;
    if methods.contains(&0) {
        s.write_all(&[5, 0]).await.ok()?;
    } else if methods.contains(&2) {
        s.write_all(&[5, 2]).await.ok()?;
        // RFC 1929: version 1, user, password; any is accepted.
        if s.read_u8().await.ok()? != 1 {
            return None;
        }
        let ulen = s.read_u8().await.ok()? as usize;
        let mut skip = vec![0u8; ulen];
        s.read_exact(&mut skip).await.ok()?;
        let plen = s.read_u8().await.ok()? as usize;
        let mut skip = vec![0u8; plen];
        s.read_exact(&mut skip).await.ok()?;
        s.write_all(&[1, 0]).await.ok()?;
    } else {
        let _ = s.write_all(&[5, 0xff]).await;
        return None;
    }
    let mut h = [0u8; 4];
    s.read_exact(&mut h).await.ok()?;
    if h[0] != 5 {
        return None;
    }
    let host = match h[3] {
        1 => {
            let mut a = [0u8; 4];
            s.read_exact(&mut a).await.ok()?;
            Some(Host::Addr(IpAddr::V4(Ipv4Addr::from(a))))
        }
        3 => {
            let n = s.read_u8().await.ok()? as usize;
            let mut name = vec![0u8; n];
            s.read_exact(&mut name).await.ok()?;
            std::str::from_utf8(&name).ok().and_then(Host::parse)
        }
        4 => {
            let mut a = [0u8; 16];
            s.read_exact(&mut a).await.ok()?;
            Some(Host::Addr(IpAddr::V6(Ipv6Addr::from(a))))
        }
        _ => return Some(Err(ADDRESS_TYPE)),
    };
    let port = s.read_u16().await.ok()?;
    if h[1] != 1 {
        return Some(Err(COMMAND));
    }
    Some(match host {
        Some(host) => Ok((host, port)),
        None => Err(HOST_UNREACHABLE),
    })
}

async fn reply<S: AsyncWrite + Unpin>(s: &mut S, code: u8) {
    let _ = s.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await;
    if code != OK {
        let _ = s.shutdown().await;
    }
}
