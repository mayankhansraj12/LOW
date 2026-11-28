//! A server's tool list: fetched page by page, kept in a cache file per server, and the
//! names the model sees (`mcp__<server>__<tool>`).
//!
//! The cache holds the tools as the server sent them (at most 500, 1 MiB and 20 pages),
//! with the era and version agreed, so opening a session needs no process or network:
//! `<cache>/mcp/<server>-<hash16>.json`, mode 0600. Trimming happens when specs are made,
//! so both profiles share one cache.

use super::era::{CallError, CallOpts, Era, Session, Transport};
use low_types::McpPeer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Most tools kept from one server.
pub const MAX_TOOLS: usize = 500;
/// Most bytes of tools kept from one server.
pub const MAX_BYTES: usize = 1 << 20;
/// Most pages followed.
pub const MAX_PAGES: usize = 20;

/// One server's cached list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cache {
    pub v: u32,
    pub server: String,
    /// When it was fetched, RFC 3339 in UTC.
    pub fetched: String,
    pub era: Era,
    pub protocol: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_info: Option<McpPeer>,
    #[serde(default)]
    pub list_changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_ms: Option<u64>,
    /// The tools as the server sent them.
    pub tools: Vec<Value>,
}

impl Cache {
    /// The fetch time as Settings shows it, local time (`2026-11-28 21:40`).
    pub fn listed_local(&self) -> Option<String> {
        let t: jiff::Timestamp = self.fetched.parse().ok()?;
        let secs = t.as_second();
        let local =
            jiff::Timestamp::from_second(secs + i64::from(crate::clock::utc_offset(secs))).ok()?;
        Some(local.strftime("%Y-%m-%d %H:%M").to_string())
    }

    /// The tools' own names, in listed order.
    pub fn names(&self) -> Vec<&str> {
        self.tools
            .iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str))
            .collect()
    }
}

/// `<cache>/mcp/<server>-<hash16>.json`.
pub fn cache_file(cache_dir: &Path, server: &str, hash: &str) -> PathBuf {
    cache_dir.join("mcp").join(format!("{server}-{hash}.json"))
}

pub fn read_cache(file: &Path) -> Option<Cache> {
    let text = std::fs::read(file).ok()?;
    let c: Cache = serde_json::from_slice(&text).ok()?;
    (c.v == super::config::CACHE_VERSION).then_some(c)
}

/// Write the cache file (0600), atomically.
pub fn write_cache(file: &Path, cache: &Cache) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension(format!("json.{}.tmp", std::process::id()));
    let body = serde_json::to_vec(cache).map_err(std::io::Error::other)?;
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        use std::io::Write;
        let mut f = opts.open(&tmp)?;
        f.write_all(&body)?;
    }
    std::fs::rename(&tmp, file)
}

/// Fetch every page of `tools/list`, within `timeout` per page. With the last page's
/// `ttlMs`.
pub async fn fetch(
    t: &dyn Transport,
    session: &Session,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<(Vec<Value>, Option<u64>), CallError> {
    let mut tools = Vec::new();
    let mut bytes = 0usize;
    let mut cursor: Option<String> = None;
    let mut ttl = None;
    for _ in 0..MAX_PAGES {
        let params = match &cursor {
            Some(c) => json!({"cursor": c}),
            None => json!({}),
        };
        let opts = CallOpts {
            cancel: Some(cancel.clone()),
            ..CallOpts::within(timeout)
        };
        let r = session.call(t, "tools/list", params, opts).await?;
        ttl = r.get("ttlMs").and_then(Value::as_u64).or(ttl);
        for tool in r
            .get("tools")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if tool.get("name").and_then(Value::as_str).is_none() {
                continue;
            }
            let size = serde_json::to_string(tool).map_or(0, |s| s.len());
            if tools.len() >= MAX_TOOLS || bytes + size > MAX_BYTES {
                tracing::warn!(
                    "an MCP server lists more tools than LOW keeps; the rest are left out"
                );
                return Ok((tools, ttl));
            }
            bytes += size;
            tools.push(tool.clone());
        }
        cursor = r
            .get("nextCursor")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty())
            .map(str::to_string);
        if cursor.is_none() {
            return Ok((tools, ttl));
        }
    }
    tracing::warn!(
        "an MCP server's tool list has more than {MAX_PAGES} pages; the rest are left out"
    );
    Ok((tools, ttl))
}

/// The longest name a provider takes for a tool.
pub const MAX_NAME: usize = 64;

/// The names the model sees for `tools` (server, tool), in order: `mcp__<server>__<tool>`
/// with characters outside `[A-Za-z0-9_-]` as `_`. One that is too long, or taken
/// already (by `taken` or an earlier one), is cut to 55 characters (when longer), `_` and 8 hex digits
/// of the sha256 of its original form.
pub fn exposed_names(tools: &[(&str, &str)], taken: &[&str]) -> Vec<String> {
    let mut seen: std::collections::HashSet<String> = taken.iter().map(|s| s.to_string()).collect();
    let mut out = Vec::with_capacity(tools.len());
    for (server, tool) in tools {
        let original = format!("mcp__{server}__{tool}");
        let clean: String = original
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = if clean.len() > MAX_NAME || seen.contains(&clean) {
            let digest = crate::tools::hex(&sha2::Sha256::digest(original.as_bytes()));
            format!("{}_{}", &clean[..clean.len().min(55)], &digest[..8])
        } else {
            clean
        };
        seen.insert(name.clone());
        out.push(name);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_mapped_and_cut_to_64() {
        let long = "a".repeat(70);
        let names = exposed_names(
            &[
                ("tracker", "create_issue"),
                ("tracker", "create.issue"),
                ("tracker", "créer"),
                ("db", &long),
            ],
            &["read"],
        );
        assert_eq!(names[0], "mcp__tracker__create_issue");
        // `create.issue` maps onto the first: hashed.
        assert_eq!(names[1].len(), "mcp__tracker__create_issue".len() + 9);
        assert!(names[1].starts_with("mcp__tracker__create_issue_"));
        assert_ne!(names[0], names[1]);
        assert_eq!(names[2], "mcp__tracker__cr_er");
        assert_eq!(names[3].len(), 64);
        assert!(names.iter().all(|n| {
            n.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        }));
        // The same input gives the same names.
        assert_eq!(
            names,
            exposed_names(
                &[
                    ("tracker", "create_issue"),
                    ("tracker", "create.issue"),
                    ("tracker", "créer"),
                    ("db", &long),
                ],
                &["read"],
            )
        );
    }

    #[test]
    fn the_cache_is_written_private_and_read_back() {
        let dir = std::env::temp_dir().join(format!("low-mcp-cache-{}", std::process::id()));
        let file = cache_file(&dir, "files", "0123456789abcdef");
        let c = Cache {
            v: 1,
            server: "files".into(),
            fetched: "2026-11-28T21:40:00Z".into(),
            era: Era::Modern,
            protocol: "2026-07-28".into(),
            server_info: None,
            list_changed: true,
            ttl_ms: Some(300_000),
            tools: vec![json!({"name":"read_file","inputSchema":{"type":"object"}})],
        };
        write_cache(&file, &c).unwrap();
        assert_eq!(read_cache(&file), Some(c.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(c.listed_local().unwrap().starts_with("2026-11-"));
        assert_eq!(c.names(), ["read_file"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
