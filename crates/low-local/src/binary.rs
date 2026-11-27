//! Finding and probing `llama-server`.
//!
//! LOW does not download llama.cpp in v0.1: users point it at an upstream build or a fork
//! (some quantisations, e.g. ternary PTQ1_0, need a fork). Capabilities are probed from
//! `--version`, `--list-devices` and `--help`; flags the binary lacks are dropped.

use crate::LocalError;
use crate::hw::{Gpu, parse_list_devices};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const BINARY_NAME: &str = if cfg!(windows) {
    "llama-server.exe"
} else {
    "llama-server"
};

/// Find a llama-server binary: explicit candidates first, then `$LLAMA_SERVER`, then `PATH`.
pub fn discover(candidates: &[&Path]) -> Option<PathBuf> {
    for c in candidates {
        if c.is_file() {
            return Some(c.to_path_buf());
        }
    }
    if let Some(p) = std::env::var_os("LLAMA_SERVER").map(PathBuf::from) {
        if p.is_file() {
            return Some(p);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(BINARY_NAME))
        .find(|p| p.is_file())
}

#[derive(Clone, Debug, Default)]
pub struct BinaryProbe {
    pub path: PathBuf,
    /// e.g. `0.7.0-dev`
    pub version: Option<String>,
    /// llama.cpp build number, e.g. `12232`
    pub build: Option<u32>,
    pub commit: Option<String>,
    pub devices: Vec<Gpu>,
    /// Long flags found in `--help`, e.g. `--ctx-size`.
    pub flags: BTreeSet<String>,
}

impl BinaryProbe {
    pub fn supports(&self, flag: &str) -> bool {
        self.flags.is_empty() || self.flags.contains(flag)
    }

    pub fn describe(&self) -> String {
        let mut s = String::new();
        if let Some(v) = &self.version {
            s.push_str(v);
        }
        if let Some(b) = self.build {
            s.push_str(&format!(" (build {b})"));
        }
        if s.is_empty() {
            "unknown version".into()
        } else {
            s
        }
    }
}

async fn run(path: &Path, args: &[&str], secs: u64) -> Result<String, LocalError> {
    let fut = tokio::process::Command::new(path)
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(secs), fut)
        .await
        .map_err(|_| LocalError::Timeout {
            what: format!("{} {}", path.display(), args.join(" ")),
            secs,
        })??;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok(text)
}

/// Run `--version`, `--list-devices` and `--help`.
pub async fn probe(path: &Path) -> Result<BinaryProbe, LocalError> {
    let version_text = run(path, &["--version"], 20).await?;
    let (version, build, commit) = parse_version(&version_text);
    let devices = run(path, &["--list-devices"], 30)
        .await
        .map(|t| parse_list_devices(&t))
        .unwrap_or_default();
    let flags = run(path, &["--help"], 20)
        .await
        .map(|t| parse_flags(&t))
        .unwrap_or_default();
    Ok(BinaryProbe {
        path: path.to_path_buf(),
        version,
        build,
        commit,
        devices,
        flags,
    })
}

/// Parse `version: 0.7.0-dev (build 12232, commit f70247610)` (also older `version: 4567 (abc)`).
pub fn parse_version(text: &str) -> (Option<String>, Option<u32>, Option<String>) {
    let Some(line) = text
        .lines()
        .find(|l| l.trim_start().starts_with("version:"))
    else {
        return (None, None, None);
    };
    let rest = line.trim_start().trim_start_matches("version:").trim();
    let (head, paren) = match rest.split_once('(') {
        Some((h, p)) => (h.trim(), p.trim_end_matches(')')),
        None => (rest, ""),
    };
    let mut build = None;
    let mut commit = None;
    for part in paren.split(',').map(str::trim) {
        if let Some(b) = part.strip_prefix("build ") {
            build = b.trim().parse().ok();
        } else if let Some(c) = part.strip_prefix("commit ") {
            commit = Some(c.trim().to_string());
        } else if !part.is_empty()
            && commit.is_none()
            && part.chars().all(|c| c.is_ascii_hexdigit())
        {
            commit = Some(part.to_string());
        }
    }
    if build.is_none() {
        build = head.parse().ok();
    }
    (
        Some(head.to_string()).filter(|s| !s.is_empty()),
        build,
        commit,
    )
}

/// Collect long flags (`--name`) that start option lines in `--help` output.
pub fn parse_flags(text: &str) -> BTreeSet<String> {
    // Argument placeholders such as `N`, `TYPE`, `[on|off|auto]` or `<file>`.
    fn is_placeholder(tok: &str) -> bool {
        tok.starts_with('[')
            || tok.starts_with('<')
            || tok
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || "_|,.=-".contains(c))
    }
    let mut flags = BTreeSet::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with('-') {
            continue;
        }
        // Walk the flag column (`-c,    --ctx-size N`) and stop where the description starts.
        for tok in trimmed.split_whitespace() {
            if let Some(long) = tok.strip_prefix("--") {
                let name: String = long
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect();
                if !name.is_empty() {
                    flags.insert(format!("--{name}"));
                }
            } else if !(tok.starts_with('-') || is_placeholder(tok)) {
                break;
            }
        }
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fork_and_upstream_versions() {
        let (v, b, c) =
            parse_version("version: 0.7.0-dev (build 12232, commit f70247610)\nbuilt with clang");
        assert_eq!(v.as_deref(), Some("0.7.0-dev"));
        assert_eq!(b, Some(12232));
        assert_eq!(c.as_deref(), Some("f70247610"));
        let (_, b, c) = parse_version("version: 4567 (2fb3c32a)");
        assert_eq!(b, Some(4567));
        assert_eq!(c.as_deref(), Some("2fb3c32a"));
    }

    #[test]
    fn parses_help_flags() {
        let help = "-c,    --ctx-size N                     size of the prompt context\n\
                    -fa,   --flash-attn [on|off|auto]       set Flash Attention use\n\
                    -ctk,  --cache-type-k TYPE              KV cache data type for K\n\
                           continuation line --not-a-flag\n\
                    --swa-full                              use full-size SWA cache\n";
        let f = parse_flags(help);
        assert!(f.contains("--ctx-size"));
        assert!(f.contains("--flash-attn"));
        assert!(f.contains("--cache-type-k"));
        assert!(f.contains("--swa-full"));
        assert!(!f.contains("--not-a-flag"));
    }
}
