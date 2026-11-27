//! `fetch`: GET a public web page as text.

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, parse_input, str_field};
use async_trait::async_trait;
use futures_util::StreamExt;
use low_types::{ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::IpAddr;
use std::time::Duration;

const MAX_BYTES: usize = 5 * 1024 * 1024;

pub struct Fetch;

#[derive(Deserialize)]
struct FetchIn {
    url: String,
}

fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]) // CGNAT
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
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
    fn title(&self, input: &Value) -> String {
        format!("fetch {}", str_field(input, "url"))
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: FetchIn = parse_input(&input, r#"{"url": "https://docs.rs/serde"}"#)?;
        let url =
            reqwest::Url::parse(&a.url).map_err(|e| ToolError::Invalid(format!("bad URL: {e}")))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(ToolError::Invalid(
                "only http and https URLs can be fetched".into(),
            ));
        }
        let host = url
            .host_str()
            .ok_or_else(|| ToolError::Invalid("URL has no host".into()))?
            .to_string();
        let port = url.port_or_known_default().unwrap_or(443);
        if host == "localhost" || host.ends_with(".local") {
            return Err(ToolError::Invalid(
                "local addresses cannot be fetched".into(),
            ));
        }
        let addrs = tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| ToolError::Failed(format!("cannot resolve {host}: {e}")))?;
        for addr in addrs {
            if is_private(addr.ip()) {
                return Err(ToolError::Invalid(format!(
                    "{host} resolves to a private address; blocked"
                )));
            }
        }
        let client = low_providers::http::client(Duration::from_secs(10));
        let send = client
            .get(url.clone())
            .timeout(Duration::from_secs(20))
            .send();
        let resp = tokio::select! {
            r = send => r.map_err(|e| ToolError::Failed(format!("request failed: {e}")))?,
            _ = cx.cancel.cancelled() => return Err(ToolError::Cancelled),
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
    fn private_addresses_are_detected() {
        assert!(is_private("10.0.0.1".parse().unwrap()));
        assert!(is_private("127.0.0.1".parse().unwrap()));
        assert!(is_private("::1".parse().unwrap()));
        assert!(is_private("100.64.1.1".parse().unwrap()));
        assert!(!is_private("1.1.1.1".parse().unwrap()));
    }
}
