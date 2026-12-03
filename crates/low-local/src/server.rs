//! llama-server lifecycle: spawn, watch the log, wait for health, adopt, stop.
//!
//! Servers are detached (own process group, output to a log file) and recorded in
//! `<state>/servers/<model>.json`, so a later `low` process (or the other UI after a
//! TUI <-> GUI switch) can adopt a running server instead of reloading the model.
//! Each server listens on 127.0.0.1 with a random API key.
//!
//! While a server loads, its log's phase markers become [`ServerEvent::Stage`]s, timed
//! against the last load of the same model and settings ([`crate::load`]), at most twice
//! a second; the memory breakdown becomes [`LoadWatch::parts`]. Once per llama-server
//! build, `GET /models/sse` is tried right after the start: where it answers, the weights'
//! own fraction refines the share; anywhere else the load goes on without it, silently.

use crate::LocalError;
use crate::load::{LoadBook, LoadClock, NoBook, sse_fraction};
use crate::logparse::{LogSignal, parse_line};
use low_providers::CancellationToken;
use low_types::{LoadParts, ServerEvent};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct ServerSpec {
    pub model_id: String,
    pub model_path: PathBuf,
    pub binary: PathBuf,
    /// Arguments from the fit plan (no host/port/key).
    pub args: Vec<String>,
    pub port: Option<u16>,
    /// Abort startup when the server projects more GPU memory than this.
    pub budget_mib: Option<u64>,
    /// The llama-server build (`12232 (f70247610)`), for what it is known to report.
    pub build: Option<String>,
}

impl ServerSpec {
    /// The vision projector the server is given (`--mmproj <path>` or `-mm <path>` among
    /// its arguments), if any.
    pub fn projector(&self) -> Option<&Path> {
        projector_of(&self.args)
    }

    /// Identity of a configuration: same hash means a running server can be reused.
    pub fn hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.binary.display().to_string().as_bytes());
        for a in &self.args {
            h.update([0u8]);
            h.update(a.as_bytes());
        }
        let d = h.finalize();
        d.iter().take(8).map(|b| format!("{b:02x}")).collect()
    }
}

/// The projector file named in llama-server arguments: the value after the last
/// `--mmproj` or `-mm`, or of `--mmproj=<path>`.
pub fn projector_of(args: &[String]) -> Option<&Path> {
    let mut found = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == crate::fit::MMPROJ || a == "-mm" {
            found = it.next().map(|p| Path::new(p.as_str()));
        } else if let Some(p) = a.strip_prefix("--mmproj=") {
            found = Some(Path::new(p));
        }
    }
    found
}

/// The start error for a projector that is not there, in plain words; `None` when the
/// arguments name none or it is a file.
pub fn missing_projector(model_id: &str, args: &[String]) -> Option<String> {
    let p = projector_of(args)?;
    (!p.is_file()).then(|| {
        format!(
            "{model_id} cannot read images: its image projector {} is missing. Pull the model \
             again, or remove `mmproj` from its [[local.models]] entry to run it without images.",
            p.display()
        )
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServerRecord {
    pub model_id: String,
    pub pid: u32,
    pub port: u16,
    pub api_key: String,
    pub base_url: String,
    pub model_path: PathBuf,
    pub spec_hash: String,
    pub log: PathBuf,
    pub started_unix: u64,
    #[serde(default)]
    pub n_ctx: Option<u32>,
}

pub struct ServerManager {
    servers_dir: PathBuf,
    logs_dir: PathBuf,
    http: reqwest::Client,
    book: Arc<dyn LoadBook>,
}

/// What a start reports while it runs: the server's events, and its memory breakdown.
pub trait LoadWatch: Send + Sync {
    fn event(&self, event: ServerEvent);
    /// What the model takes, by part, summed over the devices, once the log says.
    fn parts(&self, parts: LoadParts) {
        let _ = parts;
    }
}

/// A [`LoadWatch`] over an event callback.
struct Events<'a>(&'a (dyn Fn(ServerEvent) + Send + Sync));

impl LoadWatch for Events<'_> {
    fn event(&self, event: ServerEvent) {
        (self.0)(event)
    }
}

/// The weights' fraction a `/models/sse` reader saw last, and the reader.
struct SseReader {
    latest: Arc<Mutex<Option<f32>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for SseReader {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Where the `/models/sse` probe of one start is.
enum Probe {
    /// Not tried: the build is known not to report, or the load passed the weights.
    Off,
    /// Try again on the next poll (the port may not be up yet).
    Waiting,
    Reading(SseReader),
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn random_key() -> String {
    let mut bytes = [0u8; 16];
    #[cfg(unix)]
    {
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            let _ = f.read_exact(&mut bytes);
        }
    }
    if bytes.iter().all(|&b| b == 0) {
        let mut h = Sha256::new();
        h.update(now_unix().to_le_bytes());
        h.update(std::process::id().to_le_bytes());
        h.update(format!("{:?}", Instant::now()).as_bytes());
        bytes.copy_from_slice(&h.finalize()[..16]);
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn free_port() -> Result<u16, LocalError> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")?;
    Ok(l.local_addr()?.port())
}

/// Whether a process with this pid exists.
pub fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // Signal 0 checks existence; EPERM still means "exists".
        let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
        r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
            .unwrap_or(false)
    }
}

fn terminate(pid: u32, force: bool) {
    #[cfg(unix)]
    unsafe {
        libc::kill(
            pid as libc::pid_t,
            if force { libc::SIGKILL } else { libc::SIGTERM },
        );
    }
    #[cfg(not(unix))]
    {
        let mut c = std::process::Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/T"]);
        if force {
            c.arg("/F");
        }
        let _ = c.output();
    }
}

/// Last `n` lines of a log file (for error messages).
pub fn tail(path: &Path, n: usize) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// The error of a start given up with its cancellation token.
pub const CANCELLED: &str = "llama-server startup was cancelled";

/// A server that is starting: killed when dropped before it is ready.
struct Loading(Option<std::process::Child>);

impl Loading {
    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        match self.0.as_mut() {
            Some(c) => c.try_wait(),
            None => Ok(None),
        }
    }

    fn kill(&mut self) {
        if let Some(mut c) = self.0.take() {
            terminate(c.id(), true);
            let _ = c.wait();
        }
    }
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.kill();
    }
}

impl ServerManager {
    pub fn new(servers_dir: PathBuf, logs_dir: PathBuf) -> Self {
        Self {
            servers_dir,
            logs_dir,
            http: low_providers::http::client(Duration::from_secs(2)),
            book: Arc::new(NoBook),
        }
    }

    /// Keep load times and what builds report in `book`.
    pub fn with_book(mut self, book: Arc<dyn LoadBook>) -> Self {
        self.book = book;
        self
    }

    /// The key a build is known by: its build string, else the binary's path.
    fn build_key(spec: &ServerSpec) -> String {
        spec.build
            .clone()
            .unwrap_or_else(|| format!("bin:{}", spec.binary.display()))
    }

    /// Open `/models/sse` on a starting server. `None` to try again later (nothing
    /// answers yet); `Some(Probe::Off)` when the build does not report there, which is
    /// remembered.
    async fn open_sse(&self, root: &str, api_key: &str, build: &str) -> Option<Probe> {
        let send = self
            .http
            .get(format!("{root}/models/sse"))
            .bearer_auth(api_key)
            .header("accept", "text/event-stream")
            .send();
        let resp = match tokio::time::timeout(Duration::from_secs(1), send).await {
            Ok(Ok(r)) => r,
            // Not listening yet, or slow: maybe on the next poll.
            _ => return None,
        };
        let is_stream = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"));
        if !resp.status().is_success() || !is_stream {
            tracing::debug!(
                build,
                status = resp.status().as_u16(),
                "no load progress on /models/sse"
            );
            self.book.set_sse(build, false);
            return Some(Probe::Off);
        }
        let latest = Arc::new(Mutex::new(None));
        let (out, book, build) = (latest.clone(), self.book.clone(), build.to_string());
        let task = tokio::spawn(async move {
            use futures_util::StreamExt;
            let mut bytes = resp.bytes_stream();
            let mut sse = low_providers::sse::SseParser::new();
            let mut known = false;
            while let Some(Ok(chunk)) = bytes.next().await {
                for ev in sse.push(&chunk) {
                    if let Some(v) = sse_fraction(ev.event.as_deref(), &ev.data) {
                        if !known {
                            known = true;
                            book.set_sse(&build, true);
                        }
                        *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
                    }
                }
            }
        });
        Some(Probe::Reading(SseReader { latest, task }))
    }

    fn record_path(&self, model_id: &str) -> PathBuf {
        let safe: String = model_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.servers_dir.join(format!("{safe}.json"))
    }

    /// Recorded servers whose process is still alive (stale records are removed).
    pub fn list(&self) -> Vec<ServerRecord> {
        let Ok(rd) = std::fs::read_dir(&self.servers_dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            match std::fs::read_to_string(&p)
                .ok()
                .and_then(|t| serde_json::from_str::<ServerRecord>(&t).ok())
            {
                Some(r) if pid_alive(r.pid) => out.push(r),
                _ => {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
        out.sort_by(|a, b| a.model_id.cmp(&b.model_id));
        out
    }

    pub fn get(&self, model_id: &str) -> Option<ServerRecord> {
        self.list().into_iter().find(|r| r.model_id == model_id)
    }

    /// `/health` returns 200 once the model is loaded (503 while loading).
    pub async fn health(&self, base_root: &str, api_key: &str) -> Option<u16> {
        let r = self
            .http
            .get(format!("{base_root}/health"))
            .bearer_auth(api_key)
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .ok()?;
        Some(r.status().as_u16())
    }

    async fn n_ctx(&self, root: &str, api_key: &str) -> Option<u32> {
        let v: serde_json::Value = self
            .http
            .get(format!("{root}/props"))
            .bearer_auth(api_key)
            .timeout(Duration::from_secs(3))
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        v.pointer("/default_generation_settings/n_ctx")
            .and_then(|n| n.as_u64())
            .map(|n| n as u32)
    }

    /// Reuse a healthy server with the same configuration, or start a new one.
    /// Returns the record and whether this call started the server.
    pub async fn ensure(
        &self,
        spec: &ServerSpec,
        on_event: &(dyn Fn(ServerEvent) + Send + Sync),
    ) -> Result<(ServerRecord, bool), LocalError> {
        self.ensure_cancellable(spec, on_event, &CancellationToken::new())
            .await
    }

    /// [`ServerManager::ensure`], given up when `cancel` is cancelled: a server this call
    /// started and that is not ready yet is killed, and the error is [`CANCELLED`]. A
    /// server still loading is killed too when the future is dropped.
    pub async fn ensure_cancellable(
        &self,
        spec: &ServerSpec,
        on_event: &(dyn Fn(ServerEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<(ServerRecord, bool), LocalError> {
        self.ensure_watched(spec, &Events(on_event), cancel).await
    }

    /// [`ServerManager::ensure_cancellable`], reporting the memory breakdown too.
    pub async fn ensure_watched(
        &self,
        spec: &ServerSpec,
        watch: &dyn LoadWatch,
        cancel: &CancellationToken,
    ) -> Result<(ServerRecord, bool), LocalError> {
        let on_event = |e| watch.event(e);
        let hash = spec.hash();
        if let Some(rec) = self.get(&spec.model_id) {
            let root = format!("http://127.0.0.1:{}", rec.port);
            if rec.spec_hash == hash && self.health(&root, &rec.api_key).await == Some(200) {
                on_event(ServerEvent::Ready {
                    ctx: rec.n_ctx.unwrap_or(0),
                    port: rec.port,
                });
                return Ok((rec, false));
            }
            self.stop(&spec.model_id).await?;
        }
        // A server already running has its projector loaded; a new one needs the file.
        if let Some(text) = missing_projector(&spec.model_id, &spec.args) {
            return Err(LocalError::Other(text));
        }

        std::fs::create_dir_all(&self.servers_dir)?;
        std::fs::create_dir_all(&self.logs_dir)?;
        let port = match spec.port {
            Some(p) => p,
            None => free_port()?,
        };
        let api_key = random_key();
        let log = self.logs_dir.join(format!(
            "server-{}-{}.log",
            self.record_path(&spec.model_id)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("model"),
            now_unix()
        ));
        let log_file = std::fs::File::create(&log)?;
        let mut cmd = std::process::Command::new(&spec.binary);
        cmd.args(&spec.args)
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--api-key",
                &api_key,
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::from(log_file.try_clone()?))
            .stderr(std::process::Stdio::from(log_file));
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0); // survives Ctrl+C in the UI and the parent exiting
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0000_0200 | 0x0800_0000); // new process group, no window
        }
        if cancel.is_cancelled() {
            return Err(LocalError::Other(CANCELLED.into()));
        }
        on_event(ServerEvent::Loading {
            model: spec.model_id.clone(),
        });
        let child = cmd.spawn().map_err(|e| {
            LocalError::Other(format!("cannot start {}: {e}", spec.binary.display()))
        })?;
        let pid = child.id();
        // Killed unless it becomes ready: on an error, a cancel or a dropped future.
        let mut loading = Loading(Some(child));
        let started = Instant::now();
        let at = || started.elapsed().as_millis() as u64;
        let mut clock = LoadClock::new(self.book.last(&spec.model_id, &hash));
        if let Some(ev) = clock.tick(at()) {
            on_event(ev);
        }
        let build = Self::build_key(spec);
        let mut probe = match self.book.sse(&build) {
            Some(false) => Probe::Off,
            _ => Probe::Waiting,
        };
        let mut parts: Vec<(String, LoadParts)> = Vec::new();

        let size_gb = std::fs::metadata(&spec.model_path)
            .map(|m| m.len())
            .unwrap_or(0)
            / 1_000_000_000;
        let deadline = Instant::now() + Duration::from_secs(120 + 20 * size_gb);
        let root = format!("http://127.0.0.1:{port}");
        let mut offset = 0u64;
        let mut partial = String::new();
        let mut fatal: Option<String> = None;
        loop {
            // Follow the log.
            let mut buf = String::new();
            if let Ok(mut f) = std::fs::File::open(&log)
                && f.seek(SeekFrom::Start(offset)).is_ok()
                && let Ok(n) = f.read_to_string(&mut buf)
            {
                offset += n as u64;
                partial.push_str(&buf);
            }
            while let Some(nl) = partial.find('\n') {
                let line: String = partial.drain(..=nl).collect();
                match parse_line(&line) {
                    Some(LogSignal::Projection {
                        needed_mib,
                        free_mib,
                    }) => {
                        on_event(ServerEvent::Projection {
                            needed_mib,
                            free_mib,
                        });
                        if let Some(budget) = spec.budget_mib
                            && needed_mib > budget + 256
                        {
                            loading.kill();
                            return Err(LocalError::Other(format!(
                                "llama-server projects {needed_mib} MiB of GPU memory but the budget is {budget} MiB; \
                                 stopped before loading the weights (try a smaller context or KV type)"
                            )));
                        }
                    }
                    Some(LogSignal::Fatal(msg)) => {
                        fatal.get_or_insert(msg);
                    }
                    Some(LogSignal::Mark(m)) => clock.mark(m, at()),
                    Some(LogSignal::Listening { .. }) => clock.listening(at()),
                    Some(LogSignal::Breakdown {
                        device,
                        model_mib,
                        context_mib,
                        compute_mib,
                    }) => {
                        // One row per device; a device printed again replaces its row.
                        let row = LoadParts {
                            weights_mib: model_mib,
                            kv_mib: context_mib,
                            compute_mib,
                        };
                        match parts.iter_mut().find(|(d, _)| *d == device) {
                            Some((_, p)) => *p = row,
                            None => parts.push((device, row)),
                        }
                        watch.parts(parts.iter().fold(LoadParts::default(), |a, (_, p)| {
                            LoadParts {
                                weights_mib: a.weights_mib + p.weights_mib,
                                kv_mib: a.kv_mib + p.kv_mib,
                                compute_mib: a.compute_mib + p.compute_mib,
                            }
                        }));
                    }
                    _ => {}
                }
            }
            // The weights' own fraction, where the build reports it.
            let weighing = clock.stage() <= low_types::LoadStage::Weights;
            match &probe {
                Probe::Waiting if weighing => {
                    if let Some(p) = self.open_sse(&root, &api_key, &build).await {
                        probe = p;
                    }
                }
                Probe::Waiting => probe = Probe::Off,
                Probe::Reading(r) => {
                    let v = r.latest.lock().unwrap_or_else(|e| e.into_inner()).take();
                    if let Some(v) = v {
                        clock.weights_fraction(v);
                    }
                    if !weighing {
                        probe = Probe::Off;
                    }
                }
                Probe::Off => {}
            }
            if let Some(ev) = clock.tick(at()) {
                on_event(ev);
            }
            if let Ok(Some(status)) = loading.try_wait() {
                // Gone already: nothing to kill.
                loading.0 = None;
                on_event(ServerEvent::Exited {
                    code: status.code(),
                });
                let mut msg = fatal.unwrap_or_else(|| format!("llama-server exited ({status})"));
                msg.push_str("\n  last log lines:\n");
                for l in tail(&log, 12) {
                    msg.push_str("    ");
                    msg.push_str(&l);
                    msg.push('\n');
                }
                return Err(LocalError::Other(msg));
            }
            if self.health(&root, &api_key).await == Some(200) {
                break;
            }
            if Instant::now() > deadline {
                loading.kill();
                return Err(LocalError::Timeout {
                    what: "llama-server startup".into(),
                    secs: 120 + 20 * size_gb,
                });
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                _ = cancel.cancelled() => {
                    loading.kill();
                    return Err(LocalError::Other(CANCELLED.into()));
                }
            }
        }
        // Ready: it runs on after this process, as a detached server does.
        loading.0 = None;
        drop(probe);
        self.book.record(&spec.model_id, &hash, clock.finish(at()));

        let n_ctx = self.n_ctx(&root, &api_key).await;
        let rec = ServerRecord {
            model_id: spec.model_id.clone(),
            pid,
            port,
            api_key,
            base_url: format!("{root}/v1"),
            model_path: spec.model_path.clone(),
            spec_hash: hash,
            log,
            started_unix: now_unix(),
            n_ctx,
        };
        let path = self.record_path(&spec.model_id);
        write_private(
            &path,
            &serde_json::to_vec_pretty(&rec).map_err(|e| LocalError::Other(e.to_string()))?,
        )?;
        on_event(ServerEvent::Ready {
            ctx: n_ctx.unwrap_or(0),
            port,
        });
        Ok((rec, true))
    }

    /// Stop a recorded server: SIGTERM, then SIGKILL after 5 s.
    pub async fn stop(&self, model_id: &str) -> Result<bool, LocalError> {
        let path = self.record_path(model_id);
        let rec: Option<ServerRecord> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
        let _ = std::fs::remove_file(&path);
        let Some(rec) = rec else { return Ok(false) };
        if !pid_alive(rec.pid) {
            return Ok(false);
        }
        terminate(rec.pid, false);
        let until = Instant::now() + Duration::from_secs(5);
        while pid_alive(rec.pid) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if pid_alive(rec.pid) {
            terminate(rec.pid, true);
        }
        Ok(true)
    }
}

/// Writes the record, which holds the server's key, readable only by this user from the
/// moment it exists (on Unix); a record left by an earlier run is made private too.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_hash_changes_with_args() {
        let mut s = ServerSpec {
            model_id: "m".into(),
            model_path: "/m.gguf".into(),
            binary: "/bin/llama-server".into(),
            args: vec!["-c".into(), "65536".into()],
            port: None,
            budget_mib: None,
            build: None,
        };
        let a = s.hash();
        s.args[1] = "32768".into();
        assert_ne!(a, s.hash());
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn keys_are_random_hex() {
        let a = random_key();
        let b = random_key();
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }

    /// A "llama-server" that never becomes ready and writes its pid to `pid`.
    #[cfg(unix)]
    fn never_ready(dir: &Path) -> (ServerManager, ServerSpec, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        let pid = dir.join("pid");
        let bin = dir.join("llama-server");
        std::fs::write(
            &bin,
            format!("#!/bin/sh\necho $$ > {}\nexec sleep 30\n", pid.display()),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let spec = ServerSpec {
            model_id: "m".into(),
            model_path: dir.join("m.gguf"),
            binary: bin,
            args: Vec::new(),
            port: None,
            budget_mib: None,
            build: None,
        };
        let mgr = ServerManager::new(dir.join("servers"), dir.join("logs"));
        (mgr, spec, pid)
    }

    #[cfg(unix)]
    async fn started_pid(file: &Path) -> u32 {
        for _ in 0..100 {
            if let Some(p) = std::fs::read_to_string(file)
                .ok()
                .and_then(|t| t.trim().parse().ok())
            {
                return p;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the server did not start");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_cancelled_or_dropped_start_kills_the_server() {
        let dir = std::env::temp_dir().join(format!("low-server-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (mgr, spec, pid_file) = never_ready(&dir);

        let cancel = CancellationToken::new();
        let (r, pid) = tokio::join!(mgr.ensure_cancellable(&spec, &|_| {}, &cancel), async {
            let pid = started_pid(&pid_file).await;
            cancel.cancel();
            pid
        });
        assert_eq!(r.unwrap_err().to_string(), CANCELLED);
        assert!(!pid_alive(pid), "killed when cancelled");
        assert!(mgr.list().is_empty(), "never recorded");

        let _ = std::fs::remove_file(&pid_file);
        let start = mgr.ensure(&spec, &|_| {});
        let dropped = tokio::time::timeout(Duration::from_millis(600), start).await;
        assert!(dropped.is_err(), "still loading");
        let pid = started_pid(&pid_file).await;
        assert!(!pid_alive(pid), "killed when the start was dropped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_projector_is_found_in_the_arguments_and_must_be_there() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(projector_of(&args(&["-m", "/m.gguf"])), None);
        assert_eq!(
            projector_of(&args(&["-m", "/m.gguf", "--mmproj", "/p.gguf"])),
            Some(Path::new("/p.gguf"))
        );
        assert_eq!(
            projector_of(&args(&["-mm", "/a.gguf", "--mmproj=/b.gguf"])),
            Some(Path::new("/b.gguf")),
            "the last one counts, as for llama-server"
        );
        let gone = std::env::temp_dir().join(format!("low-no-mmproj-{}.gguf", std::process::id()));
        let text = missing_projector("qwen3-vl-4b", &args(&["--mmproj", &gone.to_string_lossy()]))
            .unwrap();
        assert!(
            text.starts_with("qwen3-vl-4b cannot read images: its image projector"),
            "{text}"
        );
        assert!(text.contains("is missing"));
        assert_eq!(missing_projector("m", &args(&["-c", "8192"])), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_server_is_given_its_projector_and_a_missing_one_is_a_start_error() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("low-server-mmproj-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let seen = dir.join("args");
        let pid = dir.join("pid");
        let bin = dir.join("llama-server");
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\necho $$ > {}\necho \"$@\" > {}\nexec sleep 30\n",
                pid.display(),
                seen.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mmproj = dir.join("mmproj-F16.gguf");
        let mut spec = ServerSpec {
            model_id: "vl".into(),
            model_path: dir.join("vl.gguf"),
            binary: bin,
            args: vec![
                "-m".into(),
                dir.join("vl.gguf").display().to_string(),
                "--mmproj".into(),
                mmproj.display().to_string(),
            ],
            port: None,
            budget_mib: None,
            build: None,
        };
        let mgr = ServerManager::new(dir.join("servers"), dir.join("logs"));
        // Not there: a start error in plain words, and nothing is started.
        let e = mgr.ensure(&spec, &|_| {}).await.unwrap_err().to_string();
        assert!(
            e.contains("image projector") && e.contains("missing"),
            "{e}"
        );
        assert!(!pid.exists(), "never started");
        assert_eq!(spec.projector(), Some(mmproj.as_path()));

        std::fs::write(&mmproj, b"GGUF").unwrap();
        let cancel = CancellationToken::new();
        let (_, line) = tokio::join!(mgr.ensure_cancellable(&spec, &|_| {}, &cancel), async {
            let p = started_pid(&pid).await;
            let mut line = String::new();
            for _ in 0..100 {
                line = std::fs::read_to_string(&seen).unwrap_or_default();
                if !line.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            cancel.cancel();
            let _ = p;
            line
        });
        assert!(
            line.contains(&format!("--mmproj {}", mmproj.display())),
            "{line}"
        );
        spec.args.truncate(2);
        assert_eq!(spec.projector(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn current_process_is_alive() {
        assert!(pid_alive(std::process::id()));
    }

    /// A book in memory: what a start recorded and probed.
    #[cfg(unix)]
    #[derive(Default)]
    struct Book {
        loads: Mutex<std::collections::HashMap<(String, String), crate::load::LoadTimes>>,
        sse: Mutex<std::collections::HashMap<String, bool>>,
    }

    #[cfg(unix)]
    impl LoadBook for Book {
        fn last(&self, model: &str, settings: &str) -> Option<crate::load::LoadTimes> {
            let key = (model.to_string(), settings.to_string());
            self.loads.lock().unwrap().get(&key).copied()
        }
        fn record(&self, model: &str, settings: &str, times: crate::load::LoadTimes) {
            let key = (model.to_string(), settings.to_string());
            self.loads.lock().unwrap().insert(key, times);
        }
        fn sse(&self, build: &str) -> Option<bool> {
            self.sse.lock().unwrap().get(build).copied()
        }
        fn set_sse(&self, build: &str, works: bool) {
            self.sse.lock().unwrap().insert(build.to_string(), works);
        }
    }

    /// The HTTP side of a fake llama-server on `port`: `/health` is 503 until the script
    /// touched `ready`, `/props` names the context, and `/models/sse` either streams a
    /// weights fraction of 0.5 (`sse`) or answers 503 as build 12232 does.
    #[cfg(unix)]
    async fn fake_http(ready: PathBuf, sse: bool) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = l.accept().await else {
                    return;
                };
                let ready = ready.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let up = ready.exists();
                    let reply = |status: &str, ctype: &str, body: &str| {
                        format!(
                            "HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    };
                    let loading = r#"{"error":{"code":503,"message":"Loading model","type":"unavailable_error"}}"#;
                    if head.starts_with("GET /models/sse") && sse {
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n",
                            )
                            .await;
                        for _ in 0..40 {
                            let ev = r#"data: {"model":"m","event":"status_change","data":{"status":"loading","progress":{"value":0.5}}}"#;
                            if sock
                                .write_all(format!("{ev}\n\n").as_bytes())
                                .await
                                .is_err()
                            {
                                return;
                            }
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                        return;
                    }
                    let out = if !up {
                        reply("503 Service Unavailable", "application/json", loading)
                    } else if head.starts_with("GET /props") {
                        reply(
                            "200 OK",
                            "application/json",
                            r#"{"default_generation_settings":{"n_ctx":4096}}"#,
                        )
                    } else {
                        reply("200 OK", "application/json", r#"{"status":"ok"}"#)
                    };
                    let _ = sock.write_all(out.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        port
    }

    /// A "llama-server" that prints build 12232's load markers, `weights_ms` apart from
    /// the weights' start to their end, then is ready.
    #[cfg(unix)]
    fn marking(dir: &Path, port: u16, weights_ms: u64) -> (ServerManager, ServerSpec, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        let ready = dir.join("ready");
        let bin = dir.join("llama-server");
        let w = weights_ms as f64 / 1000.0;
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\n\
                 rm -f {ready}\n\
                 echo '0.00.150.000 I common_memory_breakdown_print: |   - MTL0 (Apple M5)    | 12124 = 12123 + (10119 =  5440 +    4245 +     433) +      -10118 |'\n\
                 echo '0.00.174.946 I llama_model_loader: loaded meta data with 48 key-value pairs and 851 tensors from m.gguf (version GGUF V3 (latest))'\n\
                 sleep 0.1\n\
                 echo '0.00.230.112 I load_tensors: loading model tensors, this can take a while... (load_mode = mmap)'\n\
                 sleep {w}\n\
                 echo '0.05.272.031 I load_tensors: offloaded 65/65 layers to GPU'\n\
                 sleep 0.3\n\
                 echo '0.12.908.400 I cmn  common_init_: warming up the model with an empty run - please wait ... (--no-warmup to disable)'\n\
                 sleep 0.1\n\
                 echo '0.13.648.020 I srv  server_run_i: model loaded'\n\
                 touch {ready}\n\
                 exec sleep 30\n",
                ready = ready.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let spec = ServerSpec {
            model_id: "m".into(),
            model_path: dir.join("m.gguf"),
            binary: bin,
            args: Vec::new(),
            port: Some(port),
            budget_mib: None,
            build: Some("12232 (f70247610)".into()),
        };
        let mgr = ServerManager::new(dir.join("servers"), dir.join("logs"));
        (mgr, spec, ready)
    }

    /// What one start reported.
    #[cfg(unix)]
    #[derive(Default)]
    struct Seen {
        events: Mutex<Vec<ServerEvent>>,
        parts: Mutex<Vec<LoadParts>>,
    }

    #[cfg(unix)]
    impl LoadWatch for Seen {
        fn event(&self, event: ServerEvent) {
            self.events.lock().unwrap().push(event);
        }
        fn parts(&self, parts: LoadParts) {
            self.parts.lock().unwrap().push(parts);
        }
    }

    #[cfg(unix)]
    impl Seen {
        fn stages(&self) -> Vec<(low_types::LoadStage, Option<f32>, Option<u64>)> {
            self.events
                .lock()
                .unwrap()
                .iter()
                .filter_map(|e| match e {
                    ServerEvent::Stage {
                        stage,
                        progress,
                        eta_ms,
                    } => Some((*stage, *progress, *eta_ms)),
                    _ => None,
                })
                .collect()
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_unknown_build_reports_stages_and_a_second_load_a_time_left() {
        use low_types::LoadStage;
        let dir = std::env::temp_dir().join(format!("low-server-stages-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let port = fake_http(dir.join("ready"), false).await;
        let (mgr, spec, _) = marking(&dir, port, 800);
        let book = Arc::new(Book::default());
        let mgr = mgr.with_book(book.clone());

        let first = Seen::default();
        let (rec, started) = mgr
            .ensure_watched(&spec, &first, &CancellationToken::new())
            .await
            .unwrap();
        assert!(started);
        assert_eq!(rec.n_ctx, Some(4096));
        let stages = first.stages();
        assert_eq!(stages[0], (LoadStage::Start, None, None));
        assert!(
            stages
                .iter()
                .all(|(_, p, eta)| p.is_none() && eta.is_none()),
            "no record: no share or time left: {stages:?}"
        );
        assert!(
            stages.windows(2).all(|w| w[0].0 <= w[1].0),
            "stages move forward: {stages:?}"
        );
        assert!(
            stages.iter().any(|(s, ..)| *s == LoadStage::Weights),
            "{stages:?}"
        );
        assert_eq!(
            first.parts.lock().unwrap().last(),
            Some(&LoadParts {
                weights_mib: 5440,
                kv_mib: 4245,
                compute_mib: 433
            })
        );
        assert_eq!(
            book.sse("12232 (f70247610)"),
            Some(false),
            "the build answers 503 on /models/sse: no percentage, remembered"
        );
        let times = book.last("m", &spec.hash()).expect("the load was recorded");
        assert!(times.total_ms >= 1_100, "{times:?}");
        assert!(
            times.stages_ms[2] >= 600,
            "the weights took their time: {times:?}"
        );

        mgr.stop("m").await.unwrap();
        let _ = std::fs::remove_file(dir.join("ready"));
        let second = Seen::default();
        mgr.ensure_watched(&spec, &second, &CancellationToken::new())
            .await
            .unwrap();
        let stages = second.stages();
        assert!(
            stages
                .iter()
                .any(|(_, p, eta)| p.is_some() && eta.is_some()),
            "a second load reports a share and a time left: {stages:?}"
        );
        assert!(stages.iter().all(|(_, p, _)| p.is_none_or(|p| p <= 0.9)));
        mgr.stop("m").await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_build_that_reports_on_models_sse_places_the_weights() {
        use low_types::LoadStage;
        let dir = std::env::temp_dir().join(format!("low-server-sse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let port = fake_http(dir.join("ready"), true).await;
        let (mgr, mut spec, _) = marking(&dir, port, 1_600);
        spec.build = Some("13000 (abcdef0)".into());
        let book = Arc::new(Book::default());
        let mgr = mgr.with_book(book.clone());
        mgr.ensure_watched(&spec, &Seen::default(), &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(book.sse("13000 (abcdef0)"), Some(true));
        let times = book.last("m", &spec.hash()).unwrap();
        mgr.stop("m").await.unwrap();
        let _ = std::fs::remove_file(dir.join("ready"));

        let second = Seen::default();
        mgr.ensure_watched(&spec, &second, &CancellationToken::new())
            .await
            .unwrap();
        let begin: u64 = times.stages_ms[..2].iter().sum();
        let want = (begin as f64 + 0.5 * times.stages_ms[2] as f64) / times.total_ms as f64;
        let weights: Vec<f32> = second
            .stages()
            .into_iter()
            .filter(|(s, ..)| *s == LoadStage::Weights)
            .filter_map(|(_, p, _)| p)
            .collect();
        assert!(
            weights.iter().any(|p| (f64::from(*p) - want).abs() < 1e-3),
            "the fraction places the bar: want {want}, got {weights:?} of {:?} after {times:?}",
            second.stages()
        );
        mgr.stop("m").await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
