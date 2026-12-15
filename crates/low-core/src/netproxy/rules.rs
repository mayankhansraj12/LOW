//! What the allowlist holds: entries from `[sandbox] allow_domains` and the chosen
//! `allow_sets`, and the addresses a name may resolve to.
//!
//! - An entry names a domain, which covers its subdomains (`example.com` covers
//!   `api.example.com`), or an address (`10.1.2.3`), which covers only itself.
//! - Ports 80 and 443 unless the entry names one (`internal.example.com:8443`).
//! - A name resolves through the system's resolver, and an address that is loopback,
//!   private, link-local or otherwise not on the internet is refused: a domain cannot be
//!   pointed at this computer or its network (DNS rebinding). To reach such an address,
//!   allow the address itself.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// A host as a request names it: a domain name (lower case, no trailing dot) or an
/// address.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Host {
    Name(String),
    Addr(IpAddr),
}

impl Host {
    /// `Example.COM.` → `example.com`; `[::1]` and `10.1.2.3` → addresses. `None` for
    /// anything that is not a host name (spaces, slashes, an empty label).
    pub fn parse(s: &str) -> Option<Host> {
        let s = s.trim();
        let bare = s
            .strip_prefix('[')
            .and_then(|r| r.strip_suffix(']'))
            .unwrap_or(s);
        if let Ok(ip) = bare.parse::<IpAddr>() {
            return Some(Host::Addr(ip));
        }
        let name = s.strip_suffix('.').unwrap_or(s).to_ascii_lowercase();
        let ok = !name.is_empty()
            && name.len() <= 253
            && name.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            });
        ok.then_some(Host::Name(name))
    }

    /// `registry.npmjs.org`, `10.1.2.3`, `::1`.
    pub fn text(&self) -> String {
        match self {
            Host::Name(n) => n.clone(),
            Host::Addr(ip) => ip.to_string(),
        }
    }
}

impl std::fmt::Display for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

/// `host:port` as a request or an entry writes it: `example.com:443`, `[::1]:8080`,
/// `10.1.2.3`; the port is `None` when not written.
pub fn split_host_port(s: &str) -> Option<(Host, Option<u16>)> {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('[') {
        let (addr, after) = rest.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => Some(p.parse().ok()?),
            None if after.is_empty() => None,
            None => return None,
        };
        return Some((Host::Addr(addr.parse().ok()?), port));
    }
    // A bare IPv6 address has more than one colon and no port.
    if s.matches(':').count() > 1 {
        return Some((Host::Addr(s.parse().ok()?), None));
    }
    match s.rsplit_once(':') {
        Some((h, p)) => Some((Host::parse(h)?, Some(p.parse().ok()?))),
        None => Some((Host::parse(s)?, None)),
    }
}

/// `host` or `host:port` as the allowlist shows it: the port only when it is not 80 or
/// 443.
pub fn label(host: &Host, port: u16) -> String {
    match (host, port) {
        (_, 80 | 443) => host.text(),
        (Host::Addr(IpAddr::V6(ip)), p) => format!("[{ip}]:{p}"),
        (h, p) => format!("{h}:{p}"),
    }
}

/// One entry of the allowlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub host: Host,
    /// `None`: ports 80 and 443.
    pub port: Option<u16>,
}

impl Entry {
    /// `example.com`, `*.example.com` (the same), `example.com:8443`, `10.1.2.3`,
    /// `[::1]:8080`. `None` for anything else (a URL, a path, a wildcard elsewhere).
    pub fn parse(s: &str) -> Option<Entry> {
        let s = s.trim();
        let s = s.strip_prefix("*.").unwrap_or(s);
        let s = s.strip_prefix('.').unwrap_or(s);
        if s.contains('/') || s.contains('*') || s.contains('@') {
            return None;
        }
        let (host, port) = split_host_port(s)?;
        if port == Some(0) {
            return None;
        }
        Some(Entry { host, port })
    }

    /// The entry an answer grants: the host on the port asked, which for 80 and 443 is
    /// both.
    pub fn granted(host: &Host, port: u16) -> Entry {
        Entry {
            host: host.clone(),
            port: (!matches!(port, 80 | 443)).then_some(port),
        }
    }

    /// Whether it covers `host` on `port`.
    pub fn covers(&self, host: &Host, port: u16) -> bool {
        let port_ok = match self.port {
            Some(p) => p == port,
            None => matches!(port, 80 | 443),
        };
        port_ok
            && match (&self.host, host) {
                (Host::Name(d), Host::Name(h)) => {
                    h == d
                        || (h.len() > d.len() && h.ends_with(d.as_str()) && {
                            h.as_bytes()[h.len() - d.len() - 1] == b'.'
                        })
                }
                (Host::Addr(a), Host::Addr(b)) => same_addr(*a, *b),
                _ => false,
            }
    }

    /// As config.toml and the session log write it.
    pub fn text(&self) -> String {
        match self.port {
            Some(p) => label(&self.host, p),
            None => self.host.text(),
        }
    }
}

/// `::ffff:10.1.2.3` is `10.1.2.3`.
fn same_addr(a: IpAddr, b: IpAddr) -> bool {
    canonical_ip(a) == canonical_ip(b)
}

fn canonical_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => ip,
        },
        v4 => v4,
    }
}

/// The allowlist of a session: its entries, and the names pinned to an address (the probe
/// and the tests; never from config.toml).
#[derive(Clone, Debug, Default)]
pub struct Rules {
    entries: Vec<Entry>,
    pins: HashMap<(String, u16), SocketAddr>,
}

impl Rules {
    /// The entries of `sets` (LOW's named sets, [`super::sets`]) and `domains`; with the
    /// names that were not understood, which are left out.
    pub fn new(sets: &[String], domains: &[String]) -> (Rules, Vec<String>) {
        let mut r = Rules::default();
        let mut unknown = Vec::new();
        for name in sets {
            match super::sets::find(name) {
                Some(set) => {
                    for d in set.domains {
                        r.add(d);
                    }
                }
                None => unknown.push(name.clone()),
            }
        }
        for d in domains {
            if !r.add(d) {
                unknown.push(d.clone());
            }
        }
        (r, unknown)
    }

    /// Add one entry; `false` when it does not read.
    pub fn add(&mut self, entry: &str) -> bool {
        match Entry::parse(entry) {
            Some(e) => {
                self.push(e);
                true
            }
            None => false,
        }
    }

    pub fn push(&mut self, e: Entry) {
        if !self.entries.contains(&e) {
            self.entries.push(e);
        }
    }

    /// Allow `name` on `port` and send it to `addr`, whatever that is: the probe maps a
    /// test name to its listener on 127.0.0.1 this way, and the tests a name on 443.
    pub fn pin(&mut self, name: &str, port: u16, addr: SocketAddr) {
        if let Some(Host::Name(n)) = Host::parse(name) {
            self.push(Entry {
                host: Host::Name(n.clone()),
                port: Some(port),
            });
            self.pins.insert((n, port), addr);
        }
    }

    /// Where a pinned name on `port` goes.
    pub fn pinned(&self, host: &Host, port: u16) -> Option<SocketAddr> {
        match host {
            Host::Name(n) => self.pins.get(&(n.clone(), port)).copied(),
            Host::Addr(_) => None,
        }
    }

    pub fn allows(&self, host: &Host, port: u16) -> bool {
        self.entries.iter().any(|e| e.covers(host, port))
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Whether `ip` is an address on the internet: not loopback, private, link-local, shared
/// (100.64/10), unspecified, multicast, broadcast or reserved; for IPv6 also not unique
/// local, and an embedded IPv4 address (mapped, NAT64) is judged as itself.
pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && ip.octets()[2] == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let seg = ip.segments();
    // NAT64 (64:ff9b::/96): the IPv4 address in the last 32 bits.
    if seg[0] == 0x64 && seg[1] == 0xff9b && seg[2..6] == [0, 0, 0, 0] {
        let o = ip.octets();
        return public_v4(Ipv4Addr::new(o[12], o[13], o[14], o[15]));
    }
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (seg[0] & 0xfe00) == 0xfc00
        || (seg[0] & 0xffc0) == 0xfe80
        || (seg[0] & 0xffc0) == 0xfec0
        // IPv4-compatible (::a.b.c.d), deprecated.
        || seg[..6] == [0, 0, 0, 0, 0, 0]
        // Documentation.
        || (seg[0] == 0x2001 && seg[1] == 0x0db8))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(s: &str) -> Host {
        Host::parse(s).unwrap()
    }

    #[test]
    fn hosts_are_lower_case_without_a_trailing_dot() {
        assert_eq!(
            name("Registry.NPMjs.org."),
            Host::Name("registry.npmjs.org".into())
        );
        assert_eq!(name("[::1]"), Host::Addr("::1".parse().unwrap()));
        for bad in ["", "a b", "a/b", "a..b", ".", "x:y"] {
            assert!(Host::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn entries_read_as_config_writes_them() {
        let e = Entry::parse("*.Example.com").unwrap();
        assert_eq!((e.host.text(), e.port), ("example.com".into(), None));
        let e = Entry::parse("10.1.2.3:8443").unwrap();
        assert_eq!((e.text(), e.port), ("10.1.2.3:8443".into(), Some(8443)));
        let e = Entry::parse("[::1]:8080").unwrap();
        assert_eq!(e.text(), "[::1]:8080");
        for bad in [
            "https://x.com",
            "x.com/path",
            "a.*.com",
            "user@x.com",
            "x.com:0",
            "x.com:99999",
        ] {
            assert!(Entry::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_domain_covers_its_subdomains_on_80_and_443_only() {
        let e = Entry::parse("example.com").unwrap();
        assert!(e.covers(&name("example.com"), 443));
        assert!(e.covers(&name("api.example.com"), 80));
        assert!(!e.covers(&name("badexample.com"), 443));
        assert!(!e.covers(&name("example.com.evil.org"), 443));
        assert!(!e.covers(&name("example.com"), 8443));
        let p = Entry::parse("example.com:8443").unwrap();
        assert!(p.covers(&name("x.example.com"), 8443));
        assert!(!p.covers(&name("example.com"), 443));
    }

    #[test]
    fn an_address_needs_its_own_entry() {
        let e = Entry::parse("10.1.2.3").unwrap();
        assert!(e.covers(&name("10.1.2.3"), 443));
        assert!(e.covers(&name("::ffff:10.1.2.3"), 443));
        assert!(!e.covers(&name("10.1.2.4"), 443));
        let d = Entry::parse("example.com").unwrap();
        assert!(!d.covers(&name("93.184.215.14"), 443));
    }

    #[test]
    fn rules_take_sets_and_domains_and_name_what_they_do_not_know() {
        let (r, unknown) = Rules::new(
            &["npm".into(), "nope".into()],
            &["internal.example.com".into(), "bad/entry".into()],
        );
        assert!(r.allows(&name("registry.npmjs.org"), 443));
        assert!(r.allows(&name("git.internal.example.com"), 443));
        assert!(!r.allows(&name("pypi.org"), 443));
        assert_eq!(unknown, ["nope", "bad/entry"]);
    }

    #[test]
    fn pins_allow_a_name_on_one_port_and_resolve_it() {
        let mut r = Rules::default();
        let to: SocketAddr = "127.0.0.1:4100".parse().unwrap();
        r.pin("allowed.low-probe.test", 443, to);
        let h = name("allowed.low-probe.test");
        assert!(r.allows(&h, 443));
        assert!(!r.allows(&h, 80));
        assert_eq!(r.pinned(&h, 443), Some(to));
        assert_eq!(r.pinned(&h, 80), None);
    }

    #[test]
    fn private_and_local_addresses_are_not_public() {
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.5.4",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.1",
            "::1",
            "::",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
            "::7f00:1",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "93.184.215.14",
            "1.1.1.1",
            "2606:4700:4700::1111",
            "64:ff9b::101:101",
        ] {
            assert!(public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn labels_show_the_port_only_when_it_is_not_the_default() {
        assert_eq!(label(&name("a.com"), 443), "a.com");
        assert_eq!(label(&name("a.com"), 8080), "a.com:8080");
        assert_eq!(label(&name("::1"), 8080), "[::1]:8080");
    }
}
