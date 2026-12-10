//! Downloads of release files: `SHA256SUMS` into memory, and the release's file streamed
//! to `<file>.part` while its SHA-256 is computed, renamed to `<file>` only when it
//! matches. Only https, or http to this computer ([`super::source::allowed`]), at most
//! 10 redirects (GitHub sends release files from another host), and at most
//! [`MAX_DOWNLOAD`] bytes. Nothing but `User-Agent: low` and the file's name is sent.

use super::StageError;
use super::asset::hex;
use low_providers::CancellationToken;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// The most a release file may weigh: release files are tens of megabytes.
pub const MAX_DOWNLOAD: u64 = 512 << 20;
/// The most `SHA256SUMS` may weigh.
pub const MAX_SUMS: u64 = 1 << 20;

/// The client a check uses: no redirect, and 10 s.
pub fn check_client() -> Result<reqwest::Client, String> {
    low_providers::http::install_crypto();
    reqwest::Client::builder()
        .user_agent(super::USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("cannot start an HTTP client: {e}"))
}

/// The client downloads use: at most 10 redirects, each to an address LOW may ask.
pub fn download_client() -> Result<reqwest::Client, String> {
    low_providers::http::install_crypto();
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            attempt.error("too many redirects")
        } else if !super::source::allowed(attempt.url().as_str()) {
            attempt.error("a redirect to an address that is not https")
        } else {
            attempt.follow()
        }
    });
    reqwest::Client::builder()
        .user_agent(super::USER_AGENT)
        .redirect(policy)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| format!("cannot start an HTTP client: {e}"))
}

/// The last part of `url`'s path, for messages.
fn file_of(url: &str) -> String {
    url.rsplit('/').next().unwrap_or(url).to_string()
}

/// Send a GET for `url`, refusing addresses LOW may not ask.
async fn get(
    client: &reqwest::Client,
    url: &str,
    cancel: &CancellationToken,
) -> Result<reqwest::Response, StageError> {
    let file = file_of(url);
    if !super::source::allowed(url) {
        return Err(StageError::Failed(format!(
            "LOW downloads only over https, not from {url}: nothing was changed"
        )));
    }
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(StageError::Cancelled),
        r = client.get(url).send() => r,
    }
    .map_err(|e| {
        if e.is_connect() || e.is_timeout() {
            StageError::Failed(format!(
                "could not download {file}: no answer from the releases page"
            ))
        } else if e.is_redirect() {
            StageError::Failed(format!(
                "could not download {file}: the releases page sent LOW somewhere it does not go"
            ))
        } else {
            StageError::Failed(format!("could not download {file}: {}", e.without_url()))
        }
    })?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(StageError::Failed(format!(
            "the release has no {file} (404): nothing was changed"
        )));
    }
    if !status.is_success() {
        return Err(StageError::Failed(format!(
            "could not download {file}: the releases page answered {}",
            status.as_u16()
        )));
    }
    if resp.content_length().is_some_and(|n| n > MAX_DOWNLOAD) {
        return Err(too_large(&file));
    }
    Ok(resp)
}

fn too_large(file: &str) -> StageError {
    StageError::Failed(format!(
        "{file} is larger than LOW expects: nothing was changed"
    ))
}

/// GET `url` into memory, at most `max` bytes.
pub async fn small(
    client: &reqwest::Client,
    url: &str,
    max: u64,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, StageError> {
    let file = file_of(url);
    let mut resp = get(client, url, cancel).await?;
    if resp.content_length().is_some_and(|n| n > max) {
        return Err(too_large(&file));
    }
    let mut out = Vec::new();
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(StageError::Cancelled),
            c = resp.chunk() => c,
        }
        .map_err(|e| {
            StageError::Failed(format!("could not download {file}: {}", e.without_url()))
        })?;
        let Some(chunk) = chunk else { break };
        if out.len() as u64 + chunk.len() as u64 > max {
            return Err(too_large(&file));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// `<dest>.part`.
pub fn part_of(dest: &Path) -> PathBuf {
    let mut p = dest.as_os_str().to_owned();
    p.push(".part");
    PathBuf::from(p)
}

/// Download `url` to `dest`: streamed to `<dest>.part` with its SHA-256 computed on the
/// way, at most [`MAX_DOWNLOAD`] bytes, and renamed to `dest` only when the SHA-256 is
/// `sha256`. `progress(done, total)` follows the bytes (`total` is 0 when the server does
/// not say). On any failure, or when cancelled, the partial file is deleted.
pub async fn to_file(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    sha256: &str,
    progress: &mut (dyn FnMut(u64, u64) + Send),
    cancel: &CancellationToken,
) -> Result<(), StageError> {
    let part = part_of(dest);
    let r = stream(client, url, &part, sha256, progress, cancel).await;
    match r {
        Ok(()) => std::fs::rename(&part, dest).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            StageError::Failed(format!("cannot write {}: {e}", dest.display()))
        }),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

async fn stream(
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    sha256: &str,
    progress: &mut (dyn FnMut(u64, u64) + Send),
    cancel: &CancellationToken,
) -> Result<(), StageError> {
    let file = file_of(url);
    let mut resp = get(client, url, cancel).await?;
    let total = resp.content_length().unwrap_or(0);
    let write_err = |e: std::io::Error| {
        StageError::Failed(format!(
            "cannot write {}: {e}. Nothing was changed",
            part.display()
        ))
    };
    if let Some(dir) = part.parent() {
        std::fs::create_dir_all(dir).map_err(write_err)?;
    }
    let mut out = tokio::fs::File::create(part).await.map_err(write_err)?;
    let mut hash = Sha256::new();
    let mut done = 0u64;
    progress(0, total);
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(StageError::Cancelled),
            c = resp.chunk() => c,
        }
        .map_err(|e| {
            StageError::Failed(format!("could not download {file}: {}", e.without_url()))
        })?;
        let Some(chunk) = chunk else { break };
        done += chunk.len() as u64;
        if done > MAX_DOWNLOAD {
            return Err(too_large(&file));
        }
        hash.update(&chunk);
        out.write_all(&chunk).await.map_err(write_err)?;
        progress(done, total);
    }
    out.flush().await.map_err(write_err)?;
    out.sync_all().await.map_err(write_err)?;
    drop(out);
    if total > 0 && done != total {
        return Err(StageError::Failed(format!(
            "the download of {file} was cut off: nothing was changed. Try again"
        )));
    }
    let got = hex(&hash.finalize());
    if got != sha256 {
        return Err(StageError::Failed(format!(
            "{file} does not match SHA256SUMS (expected {sha256}, got {got}): nothing was \
             changed. Try again; if it happens again, report it."
        )));
    }
    Ok(())
}
