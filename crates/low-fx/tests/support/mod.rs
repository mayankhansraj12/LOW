//! A host in a temporary home, an executor on it, a recording sink, and a small HTTP
//! server on 127.0.0.1 that answers what a test gives it. Nothing reaches the network,
//! no keychain is used and no llama-server runs.

#![allow(dead_code)]

use low_core::config::Paths;
use low_core::host::{Host, HostConfig};
use low_core::secrets::Keys;
use low_fx::Executor;
use low_types::{AppEvent, JobEvent, JobId};
use low_view::app::{AppAction, Outcome};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

pub const WAIT: Duration = Duration::from_secs(20);

/// A temporary `LOW_HOME`, removed when dropped.
pub struct Home {
    pub dir: PathBuf,
    pub paths: Paths,
}

impl Home {
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("low-fx-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let h = dir.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        Home { dir, paths }
    }

    /// Write config.toml.
    pub fn config(&self, text: &str) {
        let file = self.paths.config_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    pub fn read_config(&self) -> String {
        std::fs::read_to_string(self.paths.config_file()).unwrap_or_default()
    }

    /// A host config on this home with a fixed machine (no hardware probe, no
    /// llama-server asked for its devices).
    pub fn host_config(&self) -> HostConfig {
        let mut cfg = HostConfig::new(self.paths.clone());
        cfg.machine = Some(low_core::models::Machine {
            free_mib: 8192,
            about: "test".into(),
        });
        cfg
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What the sink got, in order.
pub struct Sunk {
    rx: mpsc::Receiver<AppAction>,
    /// Every action's `Debug`, to look for a secret in.
    pub seen: Arc<Mutex<Vec<String>>>,
}

impl Sunk {
    /// The next action that `f` takes.
    pub fn until<T>(&self, mut f: impl FnMut(AppAction) -> Option<T>) -> T {
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let a = self
                .rx
                .recv_timeout(left)
                .expect("the action the test waits for");
            if let Some(t) = f(a) {
                return t;
            }
        }
    }

    /// The next outcome.
    pub fn outcome(&self) -> Outcome {
        self.until(|a| match a {
            AppAction::Done(o) => Some(o),
            _ => None,
        })
    }

    /// The end of job `id`: (ok, message, data).
    pub fn finished(&self, id: JobId) -> (bool, String, Option<serde_json::Value>) {
        self.until(|a| match a {
            AppAction::Host(AppEvent::Job {
                id: j,
                event: JobEvent::Finished { ok, message, data },
            }) if j == id => Some((ok, message, data)),
            _ => None,
        })
    }
}

/// An executor on a new host from `cfg`, its events forwarded, keys in the credentials
/// file of the home (no keychain).
pub fn start(cfg: HostConfig, project: Option<PathBuf>) -> (Executor, Sunk) {
    let keys = Keys::with_store(&cfg.paths, None).with_env(|_| None);
    let (host, events) = Host::start(cfg);
    start_on(host, events, keys, project)
}

pub fn start_on(
    host: Host,
    events: tokio::sync::mpsc::UnboundedReceiver<AppEvent>,
    keys: Keys,
    project: Option<PathBuf>,
) -> (Executor, Sunk) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    let fx = Executor::new(host, tokio::runtime::Handle::current(), move |a| {
        s.lock().unwrap().push(format!("{a:?}"));
        let _ = tx.lock().unwrap().send(a);
    })
    .with_project(project, vec![])
    .with_keys(keys);
    fx.forward(events);
    (fx, Sunk { rx, seen })
}

/// One request the fake server got: its first line and its headers (lowercase names).
#[derive(Clone, Debug)]
pub struct Got {
    pub line: String,
    pub headers: HashMap<String, String>,
}

/// An HTTP server on 127.0.0.1 answering `GET path` with the JSON given, 404 otherwise.
pub struct Fake {
    pub url: String,
    pub got: Arc<Mutex<Vec<Got>>>,
}

impl Fake {
    pub fn start(routes: &[(&str, &str)]) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let routes: HashMap<String, String> = routes
            .iter()
            .map(|(p, b)| (p.to_string(), b.to_string()))
            .collect();
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let mut headers = HashMap::new();
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                        break;
                    }
                    if let Some((k, v)) = h.split_once(':') {
                        headers.insert(k.trim().to_lowercase(), v.trim().to_string());
                    }
                }
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                g.lock().unwrap().push(Got {
                    line: line.trim().to_string(),
                    headers,
                });
                let (status, body) = match routes.get(path.split('?').next().unwrap_or("")) {
                    Some(b) => ("200 OK", b.clone()),
                    None => ("404 Not Found", "{\"error\":\"not found\"}".to_string()),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Fake { url, got }
    }
}

/// A folder in `home` to be a project.
pub fn folder(home: &Path, name: &str) -> PathBuf {
    let p = home.join(name);
    std::fs::create_dir_all(&p).unwrap();
    p
}
