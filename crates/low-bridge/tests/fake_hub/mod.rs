//! A Hugging Face hub and two provider APIs on 127.0.0.1, for the jobs tests: repos of
//! GGUF files with ranged downloads (paced so that progress shows, and optionally cut off
//! and held open, like a download in progress), Anthropic's model list and Ollama's tags.
//! Plain threads, so the tests need nothing more of tokio.

#![allow(dead_code)]

use low_local::gguf::builder::{Builder, V};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The key the fake Anthropic API accepts.
pub const GOOD_KEY: &str = "test-key-not-real";

/// A small GGUF whose header parses, with a trained context of `ctx`, about `size` bytes
/// long (the weights are not zero, so a cut-off file is told apart from a whole one).
pub fn model(name: &str, ctx: u32, size: usize) -> Vec<u8> {
    let tokens: Vec<String> = (0..3000).map(|i| format!("tok{i}")).collect();
    let weights = (size as u64).saturating_sub(200_000).max(65_536);
    let mut data = Builder::new()
        .kv("general.architecture", V::Str("llama".into()))
        .kv("general.name", V::Str(name.into()))
        .kv("llama.block_count", V::U32(2))
        .kv("llama.context_length", V::U32(ctx))
        .kv("llama.embedding_length", V::U32(256))
        .kv("llama.attention.head_count", V::U32(4))
        .kv("llama.attention.head_count_kv", V::U32(2))
        .kv("tokenizer.ggml.tokens", V::ArrStr(tokens))
        .tensor("token_embd.weight", &[256, 3000], 0, 96_000)
        .tensor("blk.0.attn_q.weight", &[256, 256], 0, weights)
        .build();
    let n = data.len();
    for (i, b) in data[n - 1000..].iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    data
}

/// One request the server saw.
#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    pub headers: Vec<(String, String)>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

struct File {
    name: String,
    data: Arc<Vec<u8>>,
    sha256: String,
}

struct Repo {
    commit: String,
    files: Vec<File>,
}

#[derive(Default)]
struct State {
    repos: Mutex<HashMap<String, Repo>>,
    /// Downloads of whole files stop after this many bytes and hold the connection open.
    stall: Mutex<Option<usize>>,
    stalled: AtomicBool,
    /// Bytes per step of a download, and the pause after each step.
    pace: Mutex<Option<(usize, Duration)>>,
    /// Ollama's models.
    tags: Mutex<Vec<String>>,
    /// Models the good Anthropic key may use.
    claude: Mutex<Vec<String>>,
    seen: Mutex<Vec<Seen>>,
}

pub struct FakeHub {
    /// `http://127.0.0.1:<port>`
    pub url: String,
    state: Arc<State>,
}

impl FakeHub {
    pub fn start() -> FakeHub {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(State::default());
        let s = state.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { return };
                let s = s.clone();
                std::thread::spawn(move || serve(conn, &s));
            }
        });
        FakeHub { url, state }
    }

    /// A repo at `commit` with these files. `scratch` is where checksums are worked out.
    pub fn repo(&self, repo: &str, commit: &str, files: &[(&str, Vec<u8>)], scratch: &Path) {
        std::fs::create_dir_all(scratch).unwrap();
        let files = files
            .iter()
            .map(|(name, data)| {
                let tmp = scratch.join(format!("sha-{}", name.replace('/', "_")));
                std::fs::write(&tmp, data).unwrap();
                let sha256 = low_local::hf::sha256_file(&tmp).unwrap();
                let _ = std::fs::remove_file(&tmp);
                File {
                    name: name.to_string(),
                    data: Arc::new(data.clone()),
                    sha256,
                }
            })
            .collect();
        self.state.repos.lock().unwrap().insert(
            repo.to_string(),
            Repo {
                commit: commit.to_string(),
                files,
            },
        );
    }

    pub fn file(&self, repo: &str, name: &str) -> Arc<Vec<u8>> {
        let repos = self.state.repos.lock().unwrap();
        let f = repos[repo].files.iter().find(|f| f.name == name).unwrap();
        f.data.clone()
    }

    /// Cut whole-file downloads off after `n` bytes (`None`: send everything).
    pub fn stall_after(&self, n: Option<usize>) {
        *self.state.stall.lock().unwrap() = n;
        self.state.stalled.store(false, Ordering::SeqCst);
    }

    /// A download was cut off.
    pub fn has_stalled(&self) -> bool {
        self.state.stalled.load(Ordering::SeqCst)
    }

    /// Send downloads `step` bytes at a time with `pause` after each step.
    pub fn pace(&self, step: usize, pause: Duration) {
        *self.state.pace.lock().unwrap() = Some((step, pause));
    }

    pub fn ollama_models(&self, names: &[&str]) {
        *self.state.tags.lock().unwrap() = names.iter().map(|s| s.to_string()).collect();
    }

    pub fn claude_models(&self, ids: &[&str]) {
        *self.state.claude.lock().unwrap() = ids.iter().map(|s| s.to_string()).collect();
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.state.seen.lock().unwrap().clone()
    }

    /// Wait (at most `wait`) until a download was cut off, and a moment more, so the client
    /// has written what it got.
    pub fn until_stalled(&self, wait: Duration) {
        let deadline = Instant::now() + wait;
        while !self.has_stalled() {
            assert!(Instant::now() < deadline, "no download was cut off");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        401 => "Unauthorized",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        _ => "Status",
    }
}

fn head(sock: &mut TcpStream, status: u16, headers: &[(&str, String)], len: usize) -> bool {
    let mut h = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (k, v) in headers {
        h.push_str(&format!("{k}: {v}\r\n"));
    }
    h.push_str(&format!(
        "content-length: {len}\r\nconnection: close\r\n\r\n"
    ));
    sock.write_all(h.as_bytes()).is_ok()
}

fn json(sock: &mut TcpStream, status: u16, body: &str) {
    let ct = [("content-type", "application/json".to_string())];
    if head(sock, status, &ct, body.len()) {
        let _ = sock.write_all(body.as_bytes());
    }
}

fn serve(mut sock: TcpStream, s: &State) {
    let mut req = Vec::new();
    let mut buf = [0u8; 4096];
    while !req.windows(4).any(|w| w == b"\r\n\r\n") {
        match sock.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => req.extend_from_slice(&buf[..n]),
        }
    }
    let text = String::from_utf8_lossy(&req).into_owned();
    let mut lines = text.lines();
    let path = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("")
        .to_string();
    let headers: Vec<(String, String)> = lines
        .take_while(|l| !l.is_empty())
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    let seen = Seen { path, headers };
    s.seen.lock().unwrap().push(seen.clone());
    let path = seen.path.as_str();

    if path == "/api/tags" {
        let models: Vec<String> = s
            .tags
            .lock()
            .unwrap()
            .iter()
            .map(|n| format!(r#"{{"name":"{n}"}}"#))
            .collect();
        return json(
            &mut sock,
            200,
            &format!(r#"{{"models":[{}]}}"#, models.join(",")),
        );
    }
    if path == "/v1/models" {
        if seen.header("x-api-key") != Some(GOOD_KEY) {
            return json(&mut sock, 401, r#"{"error":"bad key"}"#);
        }
        let data: Vec<String> = s
            .claude
            .lock()
            .unwrap()
            .iter()
            .map(|id| format!(r#"{{"id":"{id}"}}"#))
            .collect();
        return json(
            &mut sock,
            200,
            &format!(r#"{{"data":[{}]}}"#, data.join(",")),
        );
    }
    if let Some(rest) = path.strip_prefix("/api/models/") {
        let repo = rest.split("/revision/").next().unwrap_or("");
        let repos = s.repos.lock().unwrap();
        let Some(r) = repos.get(repo) else {
            return json(&mut sock, 404, r#"{"error":"Repository not found"}"#);
        };
        let siblings: Vec<String> = r
            .files
            .iter()
            .map(|f| {
                format!(
                    r#"{{"rfilename":"{}","size":{n},"lfs":{{"sha256":"{}","size":{n}}}}}"#,
                    f.name,
                    f.sha256,
                    n = f.data.len()
                )
            })
            .collect();
        let body = format!(
            r#"{{"sha":"{}","siblings":[{{"rfilename":"README.md","size":10}},{}]}}"#,
            r.commit,
            siblings.join(",")
        );
        drop(repos);
        return json(&mut sock, 200, &body);
    }
    // `/<owner>/<name>/resolve/<commit>/<file>`
    let found = path.split_once("/resolve/").and_then(|(repo, rest)| {
        let (commit, name) = rest.split_once('/')?;
        let repos = s.repos.lock().unwrap();
        let r = repos.get(repo.trim_start_matches('/'))?;
        if r.commit != commit {
            return None;
        }
        r.files
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.data.clone())
    });
    let Some(data) = found else {
        return json(&mut sock, 404, r#"{"error":"Entry not found"}"#);
    };
    let len = data.len();
    let range = seen
        .header("range")
        .and_then(|r| r.strip_prefix("bytes="))
        .map(|r| {
            let (a, b) = r.split_once('-').unwrap_or((r, ""));
            (a.parse::<usize>().unwrap_or(0), b.parse::<usize>().ok())
        });
    let pace = *s.pace.lock().unwrap();
    match range {
        Some((start, _)) if start >= len => {
            let h = [("content-range", format!("bytes */{len}"))];
            head(&mut sock, 416, &h, 0);
        }
        // A header read: at once.
        Some((start, Some(end))) => {
            let end = end.min(len - 1);
            let h = [("content-range", format!("bytes {start}-{end}/{len}"))];
            if head(&mut sock, 206, &h, end + 1 - start) {
                let _ = sock.write_all(&data[start..=end]);
            }
        }
        // A resumed download.
        Some((start, None)) => {
            let h = [("content-range", format!("bytes {start}-{}/{len}", len - 1))];
            if head(&mut sock, 206, &h, len - start) {
                send(&mut sock, &data[start..], pace, None, s);
            }
        }
        None => {
            if head(&mut sock, 200, &[], len) {
                let stall = *s.stall.lock().unwrap();
                send(&mut sock, &data, pace, stall, s);
            }
        }
    }
}

/// Write `body` in paced steps; with `stall`, stop after that many bytes and hold the
/// connection open until the client goes away (or a minute passes).
fn send(
    sock: &mut TcpStream,
    body: &[u8],
    pace: Option<(usize, Duration)>,
    stall: Option<usize>,
    s: &State,
) {
    let end = stall.map_or(body.len(), |n| n.min(body.len()));
    let (step, pause) = pace.unwrap_or((body.len().max(1), Duration::ZERO));
    let mut at = 0;
    while at < end {
        let next = (at + step).min(end);
        if sock.write_all(&body[at..next]).is_err() || sock.flush().is_err() {
            return;
        }
        at = next;
        if !pause.is_zero() {
            std::thread::sleep(pause);
        }
    }
    if stall.is_some_and(|n| n < body.len()) {
        s.stalled.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(60);
        let _ = sock.set_read_timeout(Some(Duration::from_millis(100)));
        let mut buf = [0u8; 64];
        // The client closes the connection when its download is cancelled.
        while Instant::now() < deadline {
            match sock.read(&mut buf) {
                Ok(0) => return,
                Ok(_) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => return,
            }
        }
    }
}
