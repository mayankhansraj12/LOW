//! llama-server lifecycle: spawn, watch the log, wait for health, adopt, stop.
//!
//! Servers are detached (own process group, output to a log file) and recorded in
//! `<state>/servers/<model>.json`, so a later `low` process (or the other UI after a
//! TUI <-> GUI switch) can adopt a running server instead of reloading the model.
//! Each server listens on 127.0.0.1 with a random API key.

use crate::LocalError;
use crate::logparse::{LogSignal, parse_line};
use low_providers::CancellationToken;
use low_types::ServerEvent;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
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
}

impl ServerSpec {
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
        }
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
                    _ => {}
                }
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
        std::fs::write(
            &path,
            serde_json::to_vec_pretty(&rec).map_err(|e| LocalError::Other(e.to_string()))?,
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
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
    fn current_process_is_alive() {
        assert!(pid_alive(std::process::id()));
    }
}
