//! Hugging Face downloads.
//!
//! - list a model repo at a pinned commit, grouping split GGUFs into one model
//! - read only the GGUF header of a remote file (a ranged request of a few MB), so LOW can
//!   judge how each quantisation fits this machine before downloading gigabytes
//! - download with resume (`.part` + `Range`), SHA-256 checked against the repo's LFS
//!   metadata, then renamed into place
//!
//! `HF_ENDPOINT` selects a mirror. `HF_TOKEN` is sent to huggingface.co only, never to a
//! mirror, and never follows a redirect to the download CDN.

use crate::gguf::{self, GgufError, GgufMeta};
use crate::{LocalError, MIB};
use futures_util::StreamExt;
use low_providers::http::Secret;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

pub const OFFICIAL: &str = "https://huggingface.co";

fn err(s: impl Into<String>) -> LocalError {
    LocalError::Other(s.into())
}

/// What the user typed: `owner/name`, `owner/name:Q4_K_M`, `owner/name:file.gguf`, or a
/// huggingface.co link to the repo or one of its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub repo: String,
    pub rev: Option<String>,
    pub select: Option<String>,
}

pub fn parse_spec(input: &str) -> Result<Spec, LocalError> {
    let mut s = input.trim();
    s = s.split(['?', '#']).next().unwrap_or(s);
    for p in ["https://", "http://"] {
        if let Some(r) = s.strip_prefix(p) {
            s = r;
        }
    }
    for p in ["huggingface.co/", "www.huggingface.co/", "hf.co/", "hf:"] {
        if let Some(r) = s.strip_prefix(p) {
            s = r;
            break;
        }
    }
    let s = s.trim_matches('/');
    let (head, mut select) = match s.split_once(':') {
        Some((h, sel)) if !sel.is_empty() => (h, Some(sel.to_string())),
        Some((h, _)) => (h, None),
        None => (s, None),
    };
    let parts: Vec<&str> = head.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return Err(err(format!(
            "`{input}` is not a model repo (expected owner/name, e.g. prism-ml/Ternary-Bonsai-2.5-27B-GGUF)"
        )));
    }
    let repo = format!("{}/{}", parts[0], parts[1]);
    validate_repo(&repo)?;
    let mut rev = None;
    if parts.len() > 2 {
        match parts[2] {
            "blob" | "resolve" | "tree" if parts.len() >= 4 => {
                rev = Some(parts[3].to_string());
                if parts.len() > 4 && select.is_none() {
                    select = Some(parts[4..].join("/"));
                }
            }
            _ => {
                return Err(err(format!(
                    "cannot read `{input}` as a Hugging Face model link"
                )));
            }
        }
    }
    Ok(Spec { repo, rev, select })
}

/// `owner/name`, each part made of letters, digits, `-`, `_` and `.`, and not starting with
/// a dot (the repo id becomes a folder under the models directory).
pub fn validate_repo(repo: &str) -> Result<(), LocalError> {
    let ok_part = |p: &str| {
        !p.is_empty()
            && p.len() <= 96
            && !p.starts_with('.')
            && !p.contains("..")
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    match repo.split_once('/') {
        Some((owner, name)) if ok_part(owner) && ok_part(name) => Ok(()),
        _ => Err(err(format!("`{repo}` is not a valid Hugging Face repo id"))),
    }
}

/// A repo-relative file path as a safe relative filesystem path.
fn safe_rel(path: &str) -> Result<PathBuf, LocalError> {
    let p = Path::new(path);
    let clean = !path.is_empty()
        && p.components().all(|c| match c {
            Component::Normal(s) => !s.to_string_lossy().starts_with('.'),
            _ => false,
        });
    if clean {
        Ok(p.to_path_buf())
    } else {
        Err(err(format!("refusing to save a file named `{path}`")))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoFile {
    /// Path inside the repo, e.g. `Q4_K_M/model-00001-of-00002.gguf`.
    pub path: String,
    pub size: u64,
    pub sha256: Option<String>,
}

impl RepoFile {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// A GGUF with a whole model: not a vision projector, adapter or importance matrix,
    /// and not a draft model for speculative decoding (`mtp-…`, `dflash-…`, `eagle3-…`).
    /// A full model that also carries MTP layers (`…-mtp.gguf`) still counts.
    pub fn is_model_gguf(&self) -> bool {
        let lower = self.name().to_ascii_lowercase();
        lower.ends_with(".gguf")
            && !["mmproj", "lora", "imatrix", "dflash", "eagle", "draft"]
                .iter()
                .any(|w| lower.contains(w))
            && !lower.starts_with("mtp-")
    }
}

impl RepoFile {
    /// A vision projector GGUF (`mmproj-…`), which llama-server takes with `--mmproj`.
    pub fn is_projector(&self) -> bool {
        let lower = self.name().to_ascii_lowercase();
        lower.ends_with(".gguf") && lower.contains("mmproj")
    }
}

/// The quantisation tags a projector may carry, in the order one is picked for a model
/// whose own tag none of them matches: `Q8_0` first, as it is half the size of `F16` and
/// reads images as well, then the unquantised ones.
const PROJECTOR_TAGS: [&str; 5] = ["q8_0", "f16", "bf16", "fp16", "f32"];

/// The projector to download with `model` (plan-attachments 6.4), when `files` (the repo's
/// listing) has any: one in the model's folder, or else at the repo's top level, never one
/// from another model's folder. Among those, the one whose quantisation tag matches the
/// model's (`F16` with an `F16` model, `Q8_0` with a `Q8_0` one); else by
/// [`PROJECTOR_TAGS`]; else the first by name.
pub fn projector_for(files: &[RepoFile], model: &Candidate) -> Option<RepoFile> {
    let dir = |p: &str| {
        p.rsplit_once('/')
            .map(|(d, _)| d.to_string())
            .unwrap_or_default()
    };
    let home = dir(&model.first().path);
    let mut near: Vec<&RepoFile> = files
        .iter()
        .filter(|f| f.is_projector() && dir(&f.path) == home)
        .collect();
    if near.is_empty() {
        near = files
            .iter()
            .filter(|f| f.is_projector() && !f.path.contains('/'))
            .collect();
    }
    near.sort_by(|a, b| a.path.cmp(&b.path));
    let model_name = model.first().name().to_ascii_lowercase();
    let tag_of = |f: &RepoFile| {
        let n = f.name().to_ascii_lowercase();
        PROJECTOR_TAGS.iter().position(|t| has_tag(&n, t))
    };
    let same = near.iter().find(|f| {
        tag_of(f).is_some_and(|i| {
            let t = PROJECTOR_TAGS[i];
            has_tag(&model_name, t) || (t == "fp16" && has_tag(&model_name, "f16"))
        })
    });
    same.or_else(|| {
        near.iter()
            .filter(|f| tag_of(f).is_some())
            .min_by_key(|f| tag_of(f))
    })
    .or_else(|| near.first())
    .map(|f| (*f).clone())
}

/// `name-00001-of-00003.gguf` -> (`name`, 1, 3)
pub fn split_part(path: &str) -> Option<(&str, u32, u32)> {
    let stem = path.strip_suffix(".gguf")?;
    let (rest, count) = stem.rsplit_once("-of-")?;
    let (prefix, idx) = rest.rsplit_once('-')?;
    if idx.len() != 5 || count.len() != 5 {
        return None;
    }
    Some((prefix, idx.parse().ok()?, count.parse().ok()?))
}

/// One downloadable model: a single GGUF, or all parts of a split one (first part first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub files: Vec<RepoFile>,
}

impl Candidate {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    pub fn first(&self) -> &RepoFile {
        &self.files[0]
    }

    pub fn label(&self) -> String {
        match self.files.len() {
            1 => self.files[0].path.clone(),
            n => format!("{} ({n} parts)", self.files[0].path),
        }
    }
}

/// Model GGUFs in a repo, smallest first. Incomplete split sets are left out.
pub fn candidates(files: &[RepoFile]) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut groups: BTreeMap<(String, u32), Vec<RepoFile>> = BTreeMap::new();
    for f in files.iter().filter(|f| f.is_model_gguf()) {
        match split_part(&f.path) {
            Some((prefix, _, count)) if count > 1 => groups
                .entry((prefix.to_string(), count))
                .or_default()
                .push(f.clone()),
            _ => out.push(Candidate {
                files: vec![f.clone()],
            }),
        }
    }
    for ((_, count), mut parts) in groups {
        parts.sort_by(|a, b| a.path.cmp(&b.path));
        if parts.len() == count as usize {
            out.push(Candidate { files: parts });
        }
    }
    out.sort_by_key(Candidate::size);
    out
}

/// Candidates matching a file name, or a quantisation tag such as `Q4_K_M` (any case).
pub fn select<'a>(cands: &'a [Candidate], sel: &str) -> Vec<&'a Candidate> {
    let exact: Vec<&Candidate> = cands
        .iter()
        .filter(|c| {
            c.files
                .iter()
                .any(|f| f.path.eq_ignore_ascii_case(sel) || f.name().eq_ignore_ascii_case(sel))
        })
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let tag = sel.trim_end_matches(".gguf").to_ascii_lowercase();
    cands
        .iter()
        .filter(|c| has_tag(&c.first().name().to_ascii_lowercase(), &tag))
        .collect()
}

/// Unquantised weights (`F16`, `BF16`, `F32`): meant for conversion, and about twice as
/// slow to run as `Q8_0` for no visible gain.
pub fn is_unquantized(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["bf16", "f16", "fp16", "f32", "fp32"]
        .iter()
        .any(|t| has_tag(&lower, t))
}

/// `tag` appears in `name` between separators (`q4_k` does not match `q4_k_m`).
fn has_tag(name: &str, tag: &str) -> bool {
    if tag.is_empty() {
        return false;
    }
    let name = name.strip_suffix(".gguf").unwrap_or(name);
    let b = name.as_bytes();
    name.match_indices(tag).any(|(start, m)| {
        let end = start + m.len();
        let before = start == 0 || matches!(b[start - 1], b'-' | b'.' | b'_');
        let after = end == b.len() || matches!(b[end], b'-' | b'.');
        before && after
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    /// The commit the revision points at; downloads use it so all files match.
    pub commit: Option<String>,
    pub files: Vec<RepoFile>,
}

pub fn parse_listing(v: &serde_json::Value) -> Listing {
    let files = v
        .get("siblings")
        .and_then(|s| s.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|f| {
                    let path = f.get("rfilename")?.as_str()?.to_string();
                    let size = f
                        .get("size")
                        .and_then(|s| s.as_u64())
                        .or_else(|| f.pointer("/lfs/size").and_then(|s| s.as_u64()))
                        .unwrap_or(0);
                    let sha256 = f
                        .pointer("/lfs/sha256")
                        .and_then(|s| s.as_str())
                        .filter(|s| s.len() == 64)
                        .map(str::to_ascii_lowercase);
                    Some(RepoFile { path, size, sha256 })
                })
                .collect()
        })
        .unwrap_or_default();
    Listing {
        commit: v.get("sha").and_then(|s| s.as_str()).map(str::to_string),
        files,
    }
}

/// Download progress, for a progress bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Hashing the part downloaded earlier before resuming it.
    Checking {
        bytes: u64,
    },
    Bytes {
        done: u64,
        total: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Downloaded {
    pub path: PathBuf,
    /// The complete file was already there.
    pub reused: bool,
    /// Bytes fetched by this call.
    pub fetched: u64,
}

/// Percent-encode a URL path (and `/` as well when `slash`, for revisions like `refs/pr/1`).
fn encode(s: &str, slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            b'/' if !slash => out.push('/'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Start offset of a `Content-Range: bytes 100-199/200` header.
fn content_range_start(resp: &reqwest::Response) -> Option<u64> {
    let v = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)?
        .to_str()
        .ok()?;
    v.strip_prefix("bytes ")?
        .split('-')
        .next()?
        .trim()
        .parse()
        .ok()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash_into(path: &Path, h: &mut Sha256) -> std::io::Result<()> {
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 4 * MIB as usize];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        h.update(&buf[..n]);
    }
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut h = Sha256::new();
    hash_into(path, &mut h)?;
    Ok(hex(&h.finalize()))
}

/// Free bytes on the filesystem holding `dir`, when the platform can tell.
// The statvfs field types differ between platforms, so some casts are no-ops on some.
#[allow(clippy::unnecessary_cast)]
pub fn free_space(dir: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c = CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: statvfs writes into the zeroed struct; the path is NUL-terminated.
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0 {
            return Some((s.f_bavail as u64).saturating_mul(s.f_frsize as u64));
        }
        None
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        None
    }
}

/// A Hugging Face endpoint (the official hub or a mirror).
#[derive(Clone)]
pub struct Hub {
    endpoint: String,
    token: Option<Secret>,
    http: reqwest::Client,
    /// Bytes fetched first when reading a remote GGUF header (grown as needed).
    pub header_window: u64,
}

impl Hub {
    pub fn new(endpoint: &str, token: Option<String>) -> Self {
        Self {
            endpoint: endpoint.trim_end_matches('/').to_string(),
            token: token
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .map(Secret::new),
            http: low_providers::http::client(Duration::from_secs(20)),
            header_window: 8 * MIB,
        }
    }

    /// `HF_ENDPOINT` or huggingface.co, with `HF_TOKEN` for huggingface.co only.
    pub fn from_env() -> Self {
        let endpoint = std::env::var("HF_ENDPOINT")
            .ok()
            .map(|e| e.trim().trim_end_matches('/').to_string())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| OFFICIAL.to_string());
        let token = (endpoint == OFFICIAL)
            .then(|| {
                std::env::var("HF_TOKEN")
                    .or_else(|_| std::env::var("HUGGING_FACE_HUB_TOKEN"))
                    .ok()
            })
            .flatten();
        Self::new(&endpoint, token)
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    fn get(&self, url: &str) -> reqwest::RequestBuilder {
        let rb = self.http.get(url);
        match &self.token {
            // reqwest drops this header when a redirect leaves the host (the CDN).
            Some(t) => rb.bearer_auth(t.expose()),
            None => rb,
        }
    }

    fn denied(&self, repo: &str) -> LocalError {
        err(if self.has_token() {
            format!(
                "cannot open `{repo}`: check the name, and that your HF_TOKEN can read it \
                 (gated models need their terms accepted on huggingface.co)"
            )
        } else {
            format!(
                "cannot open `{repo}`: check the name; private or gated models need HF_TOKEN \
                 (and their terms accepted on huggingface.co)"
            )
        })
    }

    pub fn file_url(&self, repo: &str, rev: &str, path: &str) -> String {
        format!(
            "{}/{repo}/resolve/{}/{}",
            self.endpoint,
            encode(rev, true),
            encode(path, false)
        )
    }

    /// The files of `repo` at `rev` (a branch, tag or commit).
    pub async fn list(&self, repo: &str, rev: &str) -> Result<Listing, LocalError> {
        validate_repo(repo)?;
        let url = format!(
            "{}/api/models/{repo}/revision/{}?blobs=true",
            self.endpoint,
            encode(rev, true)
        );
        let resp = self
            .get(&url)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| err(format!("cannot reach {}: {e}", self.endpoint)))?;
        match resp.status().as_u16() {
            200 => {}
            401 | 403 => return Err(self.denied(repo)),
            404 => {
                return Err(err(format!("no model repo `{repo}` with revision `{rev}`")));
            }
            s => return Err(err(format!("{} returned HTTP {s}", self.endpoint))),
        }
        let v: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| err(format!("unexpected reply from {}: {e}", self.endpoint)))?;
        Ok(parse_listing(&v))
    }

    /// The first `n` bytes of a file (stops reading even if the server ignores `Range`).
    async fn prefix(&self, url: &str, n: u64) -> Result<Vec<u8>, LocalError> {
        let resp = self
            .get(url)
            .header(reqwest::header::RANGE, format!("bytes=0-{}", n.max(1) - 1))
            .send()
            .await
            .map_err(|e| err(format!("cannot reach {}: {e}", self.endpoint)))?;
        match resp.status().as_u16() {
            200 | 206 => {}
            401 | 403 => return Err(err("access denied while reading the model header")),
            s => return Err(err(format!("reading the model header failed: HTTP {s}"))),
        }
        let mut buf = Vec::with_capacity(n.min(256 * MIB) as usize);
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| err(format!("reading the model header failed: {e}")))?;
            let take = (n as usize - buf.len()).min(chunk.len());
            buf.extend_from_slice(&chunk[..take]);
            if buf.len() as u64 >= n {
                break;
            }
        }
        Ok(buf)
    }

    /// Read the GGUF header of a remote file: metadata and tensor list, no weights.
    pub async fn header(
        &self,
        repo: &str,
        rev: &str,
        file: &RepoFile,
    ) -> Result<GgufMeta, LocalError> {
        let url = self.file_url(repo, rev, &file.path);
        let mut window = self.header_window.max(64);
        loop {
            let want = if file.size > 0 {
                window.min(file.size)
            } else {
                window
            };
            let buf = self.prefix(&url, want).await?;
            let got = buf.len() as u64;
            let size = file.size.max(got);
            match gguf::read_from(std::io::Cursor::new(buf), size) {
                Ok(meta) => return Ok(meta),
                Err(GgufError::Io(e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof
                        && got == want
                        && got < size
                        && window < 256 * MIB =>
                {
                    window *= 4;
                }
                Err(e) => {
                    return Err(err(format!("{} is not a readable GGUF: {e}", file.path)));
                }
            }
        }
    }

    /// Download `file` into `root` (keeping the repo's folder layout), resuming an earlier
    /// `.part` of the same file version.
    pub async fn download(
        &self,
        repo: &str,
        rev: &str,
        file: &RepoFile,
        root: &Path,
        progress: &mut (dyn FnMut(Progress) + Send),
    ) -> Result<Downloaded, LocalError> {
        let dest = root.join(safe_rel(&file.path)?);
        let dir = dest.parent().unwrap_or(root).to_path_buf();
        std::fs::create_dir_all(&dir)?;
        if let Ok(m) = std::fs::metadata(&dest)
            && m.is_file()
            && (file.size == 0 || m.len() == file.size)
        {
            return Ok(Downloaded {
                path: dest,
                reused: true,
                fetched: 0,
            });
        }
        let part = with_suffix(&dest, ".part");
        let id_file = with_suffix(&dest, ".part.id");
        let id = file
            .sha256
            .clone()
            .unwrap_or_else(|| format!("{rev}:{}", file.size));
        let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        let same_version = std::fs::read_to_string(&id_file).ok().as_deref() == Some(id.as_str());
        if have > 0 && (!same_version || (file.size > 0 && have > file.size)) {
            // Left over from another version of the file (or junk): start again.
            std::fs::remove_file(&part)?;
            have = 0;
        }
        std::fs::write(&id_file, &id)?;
        if let Some(free) = free_space(&dir) {
            let need = file.size.saturating_sub(have);
            if need > free {
                return Err(err(format!(
                    "not enough disk space for {}: needs {} more, {} free",
                    file.path,
                    crate::human_bytes(need),
                    crate::human_bytes(free)
                )));
            }
        }

        let mut hasher = Sha256::new();
        if have > 0 && file.sha256.is_some() {
            progress(Progress::Checking { bytes: have });
            hash_into(&part, &mut hasher)?;
        }
        let mut rb = self.get(&self.file_url(repo, rev, &file.path));
        if have > 0 {
            rb = rb.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let resp = rb
            .send()
            .await
            .map_err(|e| err(format!("download of {} failed: {e}", file.path)))?;
        let out = match resp.status().as_u16() {
            206 if have > 0 && content_range_start(&resp) == Some(have) => {
                std::fs::OpenOptions::new().append(true).open(&part)?
            }
            // Nothing left to fetch: an earlier run stopped after the last byte.
            416 if have > 0 && have == file.size => {
                std::fs::OpenOptions::new().append(true).open(&part)?
            }
            200 | 206 => {
                // The server sent the whole file (or an unexpected range): start over.
                have = 0;
                hasher = Sha256::new();
                std::fs::File::create(&part)?
            }
            401 | 403 => return Err(self.denied(repo)),
            404 => {
                return Err(err(format!(
                    "{} is not in {repo} at revision {rev}",
                    file.path
                )));
            }
            s => {
                return Err(err(format!("download of {} failed: HTTP {s}", file.path)));
            }
        };
        let total = if file.size > 0 {
            file.size
        } else {
            have + resp.content_length().unwrap_or(0)
        };
        let mut out = std::io::BufWriter::with_capacity(MIB as usize, out);
        let mut done = have;
        progress(Progress::Bytes { done, total });
        let mut last = Instant::now();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| {
                err(format!(
                    "download of {} was interrupted ({e}); run the same command to resume",
                    file.path
                ))
            })?;
            out.write_all(&chunk)?;
            hasher.update(&chunk);
            done += chunk.len() as u64;
            if last.elapsed() >= Duration::from_millis(200) {
                progress(Progress::Bytes { done, total });
                last = Instant::now();
            }
        }
        out.flush()?;
        drop(out);
        progress(Progress::Bytes { done, total });
        if file.size > 0 && done != file.size {
            return Err(err(format!(
                "download of {} stopped at {} of {} bytes; run the same command to resume",
                file.path, done, file.size
            )));
        }
        if let Some(expected) = &file.sha256 {
            let actual = hex(&hasher.finalize());
            if actual != *expected {
                let _ = std::fs::remove_file(&part);
                let _ = std::fs::remove_file(&id_file);
                return Err(err(format!(
                    "{} failed its checksum (expected {expected}, got {actual}); \
                     the download was discarded",
                    file.path
                )));
            }
        }
        std::fs::rename(&part, &dest)?;
        let _ = std::fs::remove_file(&id_file);
        Ok(Downloaded {
            path: dest,
            reused: false,
            fetched: done - have,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(path: &str, size: u64) -> RepoFile {
        RepoFile {
            path: path.into(),
            size,
            sha256: None,
        }
    }

    #[test]
    fn parses_specs_and_links() {
        let s = parse_spec("prism-ml/Ternary-Bonsai-2.5-27B-GGUF").unwrap();
        assert_eq!(s.repo, "prism-ml/Ternary-Bonsai-2.5-27B-GGUF");
        assert_eq!((s.rev, s.select), (None, None));
        let s = parse_spec("org/Model-GGUF:Q4_K_M").unwrap();
        assert_eq!(s.select.as_deref(), Some("Q4_K_M"));
        let s = parse_spec("https://huggingface.co/org/Model-GGUF").unwrap();
        assert_eq!(s.repo, "org/Model-GGUF");
        let s = parse_spec(
            "https://huggingface.co/org/Model-GGUF/blob/main/sub/Model-Q8_0.gguf?download=true",
        )
        .unwrap();
        assert_eq!(s.rev.as_deref(), Some("main"));
        assert_eq!(s.select.as_deref(), Some("sub/Model-Q8_0.gguf"));
        assert!(parse_spec("just-a-name").is_err());
        assert!(parse_spec("../etc/passwd").is_err());
        assert!(parse_spec("org/Model/discussions/3").is_err());
        assert!(safe_rel("../x.gguf").is_err());
        assert!(safe_rel("/abs.gguf").is_err());
        assert!(safe_rel("sub/x.gguf").is_ok());
    }

    #[test]
    fn groups_splits_and_selects_by_tag() {
        let files = vec![
            f("README.md", 4000),
            f("M-Q4_K.gguf", 400),
            f("M-Q4_K_M.gguf", 450),
            f("M-mmproj-F16.gguf", 60),
            f("mtp-M-Q8_0.gguf", 30),
            f("dflash-M-Q8_0.gguf", 30),
            f("eagle3-M-BF16.gguf", 30),
            f("big/M-Q8_0-00002-of-00002.gguf", 500),
            f("big/M-Q8_0-00001-of-00002.gguf", 500),
            f("M-F16-00001-of-00003.gguf", 900), // incomplete set
        ];
        let c = candidates(&files);
        let labels: Vec<String> = c.iter().map(Candidate::label).collect();
        assert_eq!(
            labels,
            [
                "M-Q4_K.gguf",
                "M-Q4_K_M.gguf",
                "big/M-Q8_0-00001-of-00002.gguf (2 parts)"
            ]
        );
        assert_eq!(c[2].size(), 1000);
        let hit = select(&c, "q4_k");
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].first().path, "M-Q4_K.gguf");
        assert_eq!(select(&c, "Q8_0")[0].files.len(), 2);
        assert_eq!(select(&c, "M-Q4_K_M.gguf")[0].size(), 450);
        assert!(select(&c, "Q5").is_empty());
        assert_eq!(split_part("a-b-00002-of-00010.gguf"), Some(("a-b", 2, 10)));
        assert!(is_unquantized("granite-4.2-3b-bf16.gguf"));
        assert!(is_unquantized("Qwen3.5-4B-BF16.gguf"));
        assert!(!is_unquantized("gpt-oss-20b-MXFP4.gguf"));
        assert!(!is_unquantized("Model-Q8_0.gguf"));
    }

    #[test]
    fn a_models_projector_is_picked_by_its_quantisation() {
        // Qwen/Qwen3-VL-4B-Instruct-GGUF, as listed.
        let files = vec![
            f("Qwen3VL-4B-Instruct-Q4_K_M.gguf", 2_500),
            f("Qwen3VL-4B-Instruct-Q8_0.gguf", 4_280),
            f("Qwen3VL-4B-Instruct-F16.gguf", 8_050),
            f("mmproj-Qwen3VL-4B-Instruct-F16.gguf", 836),
            f("mmproj-Qwen3VL-4B-Instruct-Q8_0.gguf", 454),
        ];
        let c = candidates(&files);
        assert_eq!(c.len(), 3, "projectors are not models");
        let pick = |sel: &str| projector_for(&files, select(&c, sel)[0]).map(|f| f.path);
        // No Q4 projector: the smaller of the good ones.
        assert_eq!(
            pick("Q4_K_M").as_deref(),
            Some("mmproj-Qwen3VL-4B-Instruct-Q8_0.gguf")
        );
        assert_eq!(
            pick("Q8_0").as_deref(),
            Some("mmproj-Qwen3VL-4B-Instruct-Q8_0.gguf")
        );
        assert_eq!(
            pick("F16").as_deref(),
            Some("mmproj-Qwen3VL-4B-Instruct-F16.gguf")
        );
        // A projector in the model's own folder first; another model's folder never.
        let files = vec![
            f("a/M-Q4_K_M.gguf", 400),
            f("a/mmproj-f16.gguf", 60),
            f("b/M-Q4_K_M.gguf", 400),
            f("b/mmproj-other.gguf", 60),
            f("mmproj-top-BF16.gguf", 60),
            f("c/M-Q4_K_M.gguf", 400),
        ];
        let c = candidates(&files);
        let path = |m: &str| {
            let cand = c.iter().find(|x| x.first().path == m).unwrap();
            projector_for(&files, cand).map(|f| f.path)
        };
        assert_eq!(
            path("a/M-Q4_K_M.gguf").as_deref(),
            Some("a/mmproj-f16.gguf")
        );
        assert_eq!(
            path("b/M-Q4_K_M.gguf").as_deref(),
            Some("b/mmproj-other.gguf")
        );
        assert_eq!(
            path("c/M-Q4_K_M.gguf").as_deref(),
            Some("mmproj-top-BF16.gguf")
        );
        // A repo without one.
        let files = vec![f("M-Q4_K_M.gguf", 400)];
        assert!(projector_for(&files, &candidates(&files)[0]).is_none());
    }

    #[test]
    fn parses_the_listing_format() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"sha":"28a7093c","siblings":[
                {"rfilename":"README.md","size":4000},
                {"rfilename":"Model-Q4_K.gguf","size":16530000000,"lfs":{"sha256":"ABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABAB","size":16530000000}},
                {"rfilename":"Model-LoRA.gguf","size":40000000}
            ]}"#,
        )
        .unwrap();
        let l = parse_listing(&v);
        assert_eq!(l.commit.as_deref(), Some("28a7093c"));
        assert_eq!(l.files.len(), 3);
        assert_eq!(l.files[1].sha256.as_deref().map(str::len), Some(64));
        assert!(l.files[1].sha256.as_deref().unwrap().starts_with("abab"));
        assert!(!l.files[2].is_model_gguf());
    }

    #[test]
    fn hashes_and_encodes() {
        let p = std::env::temp_dir().join(format!("low-hash-{}", std::process::id()));
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(
            sha256_file(&p).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = std::fs::remove_file(&p);
        assert!(free_space(&std::env::temp_dir()).unwrap_or(1) > 0);
        assert_eq!(encode("refs/pr/1", true), "refs%2Fpr%2F1");
        assert_eq!(encode("a b/c.gguf", false), "a%20b/c.gguf");
    }
}
