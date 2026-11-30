//! What LOW last learned about each provider: the key check the user last ran (Settings ›
//! Providers, "tested today, 420 ms"), kept in `<state>/providers.toml`. Written when a
//! `validate_key` job finishes; read by `keys.status`. Nothing polls.
//!
//! ```toml
//! [anthropic]
//! at_ms = 1795860000000
//! ok = true
//! latency_ms = 420
//! ```

use crate::config::Paths;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The last key check of one provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// Unix milliseconds.
    pub at_ms: i64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
}

/// `<state>/providers.toml`.
pub fn file(paths: &Paths) -> PathBuf {
    paths.state.join("providers.toml")
}

fn read(paths: &Paths) -> BTreeMap<String, Check> {
    std::fs::read_to_string(file(paths))
        .ok()
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Record that a check of `provider`'s key just finished, `ok` or not, in `latency_ms`.
/// The file is replaced whole; one that does not parse starts over.
pub fn record_check(
    paths: &Paths,
    provider: &str,
    ok: bool,
    latency_ms: Option<u64>,
) -> std::io::Result<()> {
    record_check_at(paths, provider, ok, latency_ms, now_ms())
}

/// [`record_check`] at a given time, for tests.
pub fn record_check_at(
    paths: &Paths,
    provider: &str,
    ok: bool,
    latency_ms: Option<u64>,
    at_ms: i64,
) -> std::io::Result<()> {
    let mut all = read(paths);
    all.insert(
        provider.to_string(),
        Check {
            at_ms,
            ok,
            latency_ms,
        },
    );
    let text = toml::to_string(&all).map_err(std::io::Error::other)?;
    let path = file(paths);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)
}

/// The last check of `provider`'s key, if one was recorded.
pub fn last_check(paths: &Paths, provider: &str) -> Option<Check> {
    read(paths).remove(provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(tag: &str) -> Paths {
        let root =
            std::env::temp_dir().join(format!("low-provider-state-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Paths {
            config: root.join("config"),
            data: root.join("data"),
            state: root.join("state"),
            cache: root.join("cache"),
        }
    }

    #[test]
    fn a_check_is_kept_per_provider_and_the_latest_wins() {
        let p = paths("kept");
        assert_eq!(last_check(&p, "anthropic"), None);
        record_check_at(&p, "anthropic", false, None, 1_000).unwrap();
        record_check_at(&p, "openai", true, Some(380), 2_000).unwrap();
        record_check_at(&p, "anthropic", true, Some(420), 3_000).unwrap();
        assert_eq!(
            last_check(&p, "anthropic"),
            Some(Check {
                at_ms: 3_000,
                ok: true,
                latency_ms: Some(420)
            })
        );
        assert_eq!(last_check(&p, "openai").unwrap().latency_ms, Some(380));
        assert_eq!(last_check(&p, "openrouter"), None);
        let text = std::fs::read_to_string(file(&p)).unwrap();
        assert!(
            text.contains("[anthropic]") && text.contains("latency_ms = 420"),
            "{text}"
        );
    }

    #[test]
    fn a_file_that_does_not_parse_starts_over() {
        let p = paths("broken");
        std::fs::create_dir_all(&p.state).unwrap();
        std::fs::write(file(&p), "[anthropic\n").unwrap();
        assert_eq!(last_check(&p, "anthropic"), None);
        record_check_at(&p, "anthropic", true, None, 5).unwrap();
        assert_eq!(last_check(&p, "anthropic").unwrap().at_ms, 5);
    }

    #[test]
    fn record_check_stamps_the_time_now() {
        let p = paths("now");
        record_check(&p, "anthropic", true, Some(1)).unwrap();
        assert!(last_check(&p, "anthropic").unwrap().at_ms > 1_700_000_000_000);
    }
}
