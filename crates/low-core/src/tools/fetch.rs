//! `fetch`: GET a public web page as text.

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, parse_input};
use async_trait::async_trait;
use futures_util::StreamExt;
use low_types::{ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

const MAX_BYTES: usize = 5 * 1024 * 1024;
/// The most redirects one fetch follows; each is checked as the first address was.
const MAX_REDIRECTS: usize = 10;

pub struct Fetch;

#[derive(Deserialize)]
struct FetchIn {
    url: String,
}

/// Addresses `fetch` never reaches: loopback, private, link-local (and so cloud metadata
/// at 169.254.169.254), shared, reserved and multicast ranges, and IPv6 forms that carry
/// such an IPv4 address.
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_v4(v4);
            }
            let s = v6.segments();
            // NAT64 (64:ff9b::/96) carries an IPv4 address in its last 32 bits.
            if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
                let [a, b] = s[6].to_be_bytes();
                let [c, d] = s[7].to_be_bytes();
                return is_private_v4(Ipv4Addr::new(a, b, c, d));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
        }
    }
}

fn is_private_v4(v4: Ipv4Addr) -> bool {
    let [a, b, ..] = v4.octets();
    v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || a == 0
        || a == 100 && (64..128).contains(&b) // CGNAT
        || a == 192 && b == 0 && v4.octets()[2] == 0 // IETF protocol assignments
        || a == 198 && (18..20).contains(&b) // benchmarking
        || a >= 240 // reserved
}

/// A client for one request to `url`, after checking where it goes: an http(s) URL whose
/// host is not local and whose every address is public. A name is resolved here once, and
/// the client connects only to those addresses, so it cannot resolve to a private one a
/// moment later (DNS rebinding). Redirects are not followed by the client: `run` follows
/// them itself, through this check each time.
async fn client_for(url: &reqwest::Url) -> Result<reqwest::Client, ToolError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ToolError::Invalid(
            "only http and https URLs can be fetched".into(),
        ));
    }
    let blocked = |what: &str| ToolError::Invalid(format!("{what} is a private address; blocked"));
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .user_agent(low_providers::http::USER_AGENT)
        .redirect(reqwest::redirect::Policy::none());
    let host = url
        .host_str()
        .ok_or_else(|| ToolError::Invalid("URL has no host".into()))?;
    // An IPv6 address comes in brackets.
    let literal = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = literal.parse::<IpAddr>() {
        if is_private(ip) {
            return Err(blocked(literal));
        }
    } else {
        let name = host.trim_end_matches('.').to_ascii_lowercase();
        if name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local") {
            return Err(ToolError::Invalid(
                "local addresses cannot be fetched".into(),
            ));
        }
        let port = url.port_or_known_default().unwrap_or(443);
        let addrs: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), port))
            .await
            .map_err(|e| ToolError::Failed(format!("cannot resolve {host}: {e}")))?
            .collect();
        if addrs.is_empty() {
            return Err(ToolError::Failed(format!("cannot resolve {host}")));
        }
        if addrs.iter().any(|a| is_private(a.ip())) {
            return Err(ToolError::Invalid(format!(
                "{host} resolves to a private address; blocked"
            )));
        }
        builder = builder.resolve_to_addrs(host, &addrs);
    }
    low_providers::http::install_crypto();
    builder
        .build()
        .map_err(|e| ToolError::Failed(format!("request failed: {e}")))
}

/// Where a redirect from `from` leads, when the response is one.
fn redirect_target(from: &reqwest::Url, resp: &reqwest::Response) -> Option<reqwest::Url> {
    if !resp.status().is_redirection() {
        return None;
    }
    let location = resp
        .headers()
        .get(reqwest::header::LOCATION)?
        .to_str()
        .ok()?;
    from.join(location).ok()
}

/// Very small HTML-to-text conversion: drops scripts/styles/tags, keeps line structure.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 3);
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let rest = &lower[i..];
            for skip in ["<script", "<style", "<noscript", "<svg"] {
                if rest.starts_with(skip) {
                    let close = format!("</{}", &skip[1..]);
                    match rest.find(&close) {
                        Some(end) => i += end,
                        None => i = bytes.len(),
                    }
                    break;
                }
            }
            if i >= bytes.len() {
                break;
            }
            let end = lower[i..]
                .find('>')
                .map(|e| i + e + 1)
                .unwrap_or(bytes.len());
            let tag = &lower[i..end];
            if [
                "<br", "<p", "</p", "<div", "</div", "<li", "<h1", "<h2", "<h3", "<h4", "<tr",
                "</tr", "<pre", "</pre",
            ]
            .iter()
            .any(|t| tag.starts_with(t))
            {
                out.push('\n');
            }
            if tag.starts_with("<li") {
                out.push_str("- ");
            }
            i = end;
        } else {
            let next = lower[i..].find('<').map(|n| i + n).unwrap_or(bytes.len());
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    let mut lines: Vec<String> = Vec::new();
    for l in decoded.lines() {
        let t = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() && lines.last().is_some_and(|p| p.is_empty()) {
            continue;
        }
        lines.push(t);
    }
    lines.join("\n").trim().to_string()
}

#[async_trait]
impl Tool for Fetch {
    fn name(&self) -> &'static str {
        "fetch"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Network
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => "Download a public web page (http/https) and return it as plain text.",
            Profile::Full => {
                "Fetch a public http(s) URL with GET and return the page as plain text (HTML is converted). \
                 Private and local network addresses are blocked. Limit: 5 MB."
            }
        };
        ToolSpec {
            name: "fetch".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {"url": {"type": "string", "description": "http(s) URL"}},
                "required": ["url"]
            }),
        }
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: FetchIn = parse_input(&input, r#"{"url": "https://docs.rs/serde"}"#)?;
        let mut url =
            reqwest::Url::parse(&a.url).map_err(|e| ToolError::Invalid(format!("bad URL: {e}")))?;
        let mut redirects = 0;
        let resp = loop {
            let client = client_for(&url).await?;
            let send = client
                .get(url.clone())
                .timeout(Duration::from_secs(20))
                .send();
            let resp = tokio::select! {
                r = send => r.map_err(|e| ToolError::Failed(format!("request failed: {e}")))?,
                _ = cx.cancel.cancelled() => return Err(ToolError::Cancelled),
            };
            let Some(next) = redirect_target(&url, &resp) else {
                break resp;
            };
            redirects += 1;
            if redirects > MAX_REDIRECTS {
                return Err(ToolError::Failed(format!(
                    "more than {MAX_REDIRECTS} redirects from {}",
                    a.url
                )));
            }
            url = next;
        };
        let status = resp.status();
        let ctype = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut body = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| ToolError::Failed(format!("download failed: {e}")))?;
            body.extend_from_slice(&chunk);
            if body.len() > MAX_BYTES {
                body.truncate(MAX_BYTES);
                break;
            }
        }
        let raw = String::from_utf8_lossy(&body);
        let text = if ctype.contains("html") || raw.trim_start().starts_with('<') {
            html_to_text(&raw)
        } else {
            raw.into_owned()
        };
        let mut out = format!(
            "{} {} ({})\n\n{text}",
            status.as_u16(),
            url,
            if ctype.is_empty() {
                "unknown type"
            } else {
                &ctype
            }
        );
        if !status.is_success() {
            out.insert_str(0, "Request failed: ");
        }
        let n = text.len();
        Ok(ToolOutput::ok(out).with_detail(format!("{} · {} KB", status.as_u16(), n / 1024)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html_but_keeps_structure() {
        let t = html_to_text(
            "<html><head><style>x{}</style><script>alert(1)</script></head><body><h1>Title</h1><p>Hello &amp; welcome</p><ul><li>one</li><li>two</li></ul></body></html>",
        );
        assert!(t.contains("Title"));
        assert!(t.contains("Hello & welcome"));
        assert!(t.contains("- one"));
        assert!(!t.contains("alert"));
    }

    #[test]
    fn mapped_and_reserved_addresses_are_private() {
        for ip in [
            "::ffff:127.0.0.1",
            "::ffff:10.1.2.3",
            "::ffff:169.254.169.254",
            "64:ff9b::7f00:1",
            "64:ff9b::a9fe:a9fe",
            "169.254.169.254",
            "0.1.2.3",
            "198.18.0.1",
            "224.0.0.1",
            "240.0.0.1",
            "ff02::1",
        ] {
            assert!(is_private(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "::ffff:1.1.1.1",
            "64:ff9b::101:101",
            "2606:4700::1111",
            "8.8.8.8",
        ] {
            assert!(!is_private(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn local_and_private_hosts_are_refused_before_any_request() {
        for url in [
            "http://127.0.0.1/",
            "http://[::1]:8080/",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::ffff:192.168.1.1]/",
            "http://localhost/",
            "http://api.localhost./",
            "http://printer.local/",
            "file:///etc/passwd",
        ] {
            let url = reqwest::Url::parse(url).unwrap();
            assert!(
                matches!(client_for(&url).await, Err(ToolError::Invalid(_))),
                "{url}"
            );
        }
        // An address that is public needs no lookup and is allowed.
        let public = reqwest::Url::parse("https://1.1.1.1/").unwrap();
        assert!(client_for(&public).await.is_ok());
    }

    #[test]
    fn private_addresses_are_detected() {
        assert!(is_private("10.0.0.1".parse().unwrap()));
        assert!(is_private("127.0.0.1".parse().unwrap()));
        assert!(is_private("::1".parse().unwrap()));
        assert!(is_private("100.64.1.1".parse().unwrap()));
        assert!(!is_private("1.1.1.1".parse().unwrap()));
    }
}
