//! "Check for updates": one request to LOW's releases page, only when the user clicks
//! (or runs `low update`). Nothing checks on its own (`[app] check_updates = "never"`), and
//! a check downloads nothing (docs/updates.md).
//!
//! A check is one `GET <api>/latest` that sends `User-Agent: low` and
//! `Accept: application/vnd.github+json`, and nothing else of this computer: no version, no
//! OS, no cookies, no key. The caller's client follows no redirect and gives up after 10 s
//! ([`crate::host::Host::check_updates`]). It reads the release's `tag_name` and
//! `html_url`.

use low_types::UpdateInfo;
use std::cmp::Ordering;

/// The releases API (`<api>/latest`): GitHub's for LOW's public repository.
pub const RELEASES_API: Option<&str> =
    Some("https://api.github.com/repos/mayankhansraj12/LOW/releases");

/// The `User-Agent` a check sends: no version and no OS.
pub const USER_AGENT: &str = "low";

/// Why a check found nothing.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    /// LOW has no releases address yet.
    #[error("LOW has no public address yet")]
    NoAddress,
    /// The request failed.
    #[error("{0}")]
    Http(String),
    /// The answer was not a release.
    #[error("{0}")]
    Format(String),
}

/// This LOW's version.
pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Ask `api` for the latest release, against this LOW's version.
pub async fn check(client: &reqwest::Client, api: Option<&str>) -> Result<UpdateInfo, UpdateError> {
    check_against(client, api, current()).await
}

/// [`check`], as if this LOW were `current`. `latest` is the newer of `current` and the
/// release, so `latest == current` means there is nothing newer; `url` is the release's
/// page.
pub async fn check_against(
    client: &reqwest::Client,
    api: Option<&str>,
    current: &str,
) -> Result<UpdateInfo, UpdateError> {
    let api = api.ok_or(UpdateError::NoAddress)?;
    let url = format!("{}/latest", api.trim_end_matches('/'));
    let resp = client
        .get(&url)
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| UpdateError::Http(reason(e)))?;
    let status = resp.status();
    if status.is_redirection() {
        return Err(UpdateError::Http(
            "the releases page sent LOW somewhere else".into(),
        ));
    }
    if !status.is_success() {
        return Err(UpdateError::Http(format!(
            "the releases page answered {}",
            status.as_u16()
        )));
    }
    let body: serde_json::Value = resp.json().await.map_err(|_| {
        UpdateError::Format("the releases page did not answer with a release".into())
    })?;
    release_info(&body, current)
}

/// What a release (`tag_name`, `html_url`) means for a LOW at `current`.
pub fn release_info(body: &serde_json::Value, current: &str) -> Result<UpdateInfo, UpdateError> {
    let bad = |what: &str| UpdateError::Format(format!("the release has no {what}"));
    let tag = body
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| bad("tag_name"))?;
    let page = body
        .get("html_url")
        .and_then(serde_json::Value::as_str)
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .ok_or_else(|| bad("release page"))?;
    let release =
        version_of(tag).ok_or_else(|| UpdateError::Format(format!("`{tag}` is not a version")))?;
    let latest = if newer(&release, current) {
        release
    } else {
        current.to_string()
    };
    Ok(UpdateInfo {
        current: current.to_string(),
        latest: Some(latest),
        url: Some(page.to_string()),
    })
}

/// `v0.2.1` → `0.2.1`; `None` when it does not start with a number.
fn version_of(tag: &str) -> Option<String> {
    let t = tag.trim();
    let t = t.strip_prefix(['v', 'V']).unwrap_or(t);
    numbers(t)?;
    Some(t.to_string())
}

/// The dotted numbers of a version (`0.2.1-beta.1` → `[0, 2, 1]`), up to the first part
/// that does not start with a digit.
fn numbers(v: &str) -> Option<Vec<u64>> {
    let v = v.trim();
    let v = v.strip_prefix(['v', 'V']).unwrap_or(v);
    let mut out = Vec::new();
    for part in v.split('.') {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            break;
        }
        out.push(digits.parse().ok()?);
        if digits.len() != part.len() {
            break;
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Whether version `a` is newer than `b`, comparing dotted numbers after an optional `v`
/// (`0.10.0` is newer than `0.9.3`; `1.2` and `1.2.0` are the same).
pub fn newer(a: &str, b: &str) -> bool {
    let (Some(mut a), Some(mut b)) = (numbers(a), numbers(b)) else {
        return false;
    };
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a.cmp(&b) == Ordering::Greater
}

/// A request's failure, without its address.
fn reason(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "the releases page did not answer in 10 s".into()
    } else if e.is_connect() {
        "LOW could not reach the releases page".into()
    } else {
        e.without_url().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions_compare_as_dotted_numbers() {
        assert!(newer("0.2.1", "0.2.0"));
        assert!(newer("v0.10.0", "0.9.3"));
        assert!(newer("1.0", "0.99.99"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("v0.2.0", "0.2.0"));
        assert!(!newer("1.2", "1.2.0"));
        assert!(!newer("0.1.9", "0.2.0"));
        assert!(!newer("nightly", "0.2.0"));
        assert!(newer("0.3.0-beta.1", "0.2.0"));
    }

    #[test]
    fn a_release_is_read_against_this_version() {
        let page = "https://example.invalid/releases/v0.2.1";
        let r = json!({"tag_name": "v0.2.1", "html_url": page});
        let newer = release_info(&r, "0.2.0").unwrap();
        assert_eq!(newer.latest.as_deref(), Some("0.2.1"));
        assert_eq!(newer.url.as_deref(), Some(page));
        let same = release_info(&r, "0.2.1").unwrap();
        assert_eq!(same.latest.as_deref(), Some("0.2.1"));
        // An older release than this build: this build is the latest.
        let older = release_info(&r, "0.3.0").unwrap();
        assert_eq!(older.latest.as_deref(), Some("0.3.0"));
        assert!(release_info(&json!({"tag_name": "v1"}), "0.2.0").is_err());
        assert!(
            release_info(
                &json!({"tag_name": "v1", "html_url": "file:///etc/passwd"}),
                "0.2.0"
            )
            .is_err()
        );
        assert!(release_info(&json!({"tag_name": "latest", "html_url": page}), "0.2.0").is_err());
    }
}
