//! A small HTTP/1.1 server for tests: every request is answered by a closure, and the
//! requests are kept so a test can check what was sent.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Send only this many body bytes and then hold the connection open (a stalled
    /// download), calling `on_stall` once they are written.
    pub stall_after: Option<usize>,
    pub on_stall: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Response {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
            stall_after: None,
            on_stall: None,
        }
    }

    pub fn json(body: &str) -> Self {
        Self::new(200, body).header("content-type", "application/json")
    }

    pub fn status(status: u16) -> Self {
        Self::new(status, Vec::new())
    }

    pub fn header(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.push((k.to_string(), v.into()));
        self
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        _ => "Status",
    }
}

pub struct TestServer {
    /// `http://127.0.0.1:<port>`
    pub url: String,
    seen: Arc<Mutex<Vec<Request>>>,
}

impl TestServer {
    pub fn seen(&self) -> Vec<Request> {
        self.seen.lock().unwrap().clone()
    }
}

/// An address where nothing listens.
pub fn closed_url() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    format!("http://{addr}")
}

pub async fn serve(handler: impl Fn(&Request) -> Response + Send + Sync + 'static) -> TestServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let handler = Arc::new(handler);
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let (handler, log) = (handler.clone(), log.clone());
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n]);
                }
                let head = String::from_utf8_lossy(&req).into_owned();
                let mut lines = head.lines();
                let mut first = lines.next().unwrap_or("").split_whitespace();
                let method = first.next().unwrap_or("").to_string();
                let path = first.next().unwrap_or("").to_string();
                let headers = lines
                    .take_while(|l| !l.is_empty())
                    .filter_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        Some((k.trim().to_string(), v.trim().to_string()))
                    })
                    .collect();
                let request = Request {
                    method,
                    path,
                    headers,
                };
                log.lock().unwrap().push(request.clone());
                let resp = handler(&request);
                let mut head = format!("HTTP/1.1 {} {}\r\n", resp.status, reason(resp.status));
                for (k, v) in &resp.headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str(&format!(
                    "content-length: {}\r\nconnection: close\r\n\r\n",
                    resp.body.len()
                ));
                let _ = sock.write_all(head.as_bytes()).await;
                match resp.stall_after {
                    Some(n) => {
                        let _ = sock.write_all(&resp.body[..n.min(resp.body.len())]).await;
                        let _ = sock.flush().await;
                        if let Some(f) = &resp.on_stall {
                            f();
                        }
                        tokio::time::sleep(Duration::from_secs(60)).await;
                    }
                    None => {
                        let _ = sock.write_all(&resp.body).await;
                        let _ = sock.flush().await;
                    }
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    TestServer {
        url: format!("http://{addr}"),
        seen,
    }
}

/// The repo [`fake_hub`] serves.
pub const REPO: &str = "org/Model-GGUF";

/// A Hugging Face repo, [`REPO`] at commit `c0ffee`, with two model files
/// (`Model-Q4_K.gguf` and the larger `Model-Q8_0.gguf`) and a README.
pub struct FakeHub {
    pub server: TestServer,
    pub small: Arc<Vec<u8>>,
    pub large: Arc<Vec<u8>>,
    stall: Arc<Mutex<Option<usize>>>,
    stalled: Arc<AtomicBool>,
}

/// A small GGUF whose header parses and whose last weights are not zero.
pub fn model_bytes(extra_weights: u64) -> Vec<u8> {
    use low_local::gguf::builder::{Builder, V};
    let tokens: Vec<String> = (0..3000).map(|i| format!("tok{i}")).collect();
    let mut data = Builder::new()
        .kv("general.architecture", V::Str("llama".into()))
        .kv("general.name", V::Str("Tiny Test".into()))
        .kv("llama.block_count", V::U32(2))
        .kv("llama.context_length", V::U32(4096))
        .kv("llama.embedding_length", V::U32(256))
        .kv("llama.attention.head_count", V::U32(4))
        .kv("llama.attention.head_count_kv", V::U32(2))
        .kv("tokenizer.ggml.tokens", V::ArrStr(tokens))
        .tensor("token_embd.weight", &[256, 3000], 0, 96_000)
        .tensor(
            "blk.0.attn_q.weight",
            &[256, 256],
            0,
            65_536 + extra_weights,
        )
        .build();
    let n = data.len();
    for (i, b) in data[n - 1000..].iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    data
}

fn sha_hex(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

impl FakeHub {
    pub fn hub(&self) -> low_local::hf::Hub {
        low_local::hf::Hub::new(&self.server.url, None)
    }

    /// Cut every whole-file download off after `n` bytes; the connection then hangs.
    pub fn stall_after(&self, n: Option<usize>) {
        *self.stall.lock().unwrap() = n;
    }

    /// A download has been cut off.
    pub fn has_stalled(&self) -> bool {
        self.stalled.load(Ordering::SeqCst)
    }

    pub fn seen(&self) -> Vec<Request> {
        self.server.seen()
    }
}

pub async fn fake_hub() -> FakeHub {
    let small = Arc::new(model_bytes(0));
    let large = Arc::new(model_bytes(200_000));
    let stall: Arc<Mutex<Option<usize>>> = Arc::new(Mutex::new(None));
    let stalled = Arc::new(AtomicBool::new(false));
    let entry = |name: &str, data: &[u8]| {
        format!(
            r#"{{"rfilename":"{name}","size":{n},"lfs":{{"sha256":"{sha}","size":{n}}}}}"#,
            n = data.len(),
            sha = sha_hex(data)
        )
    };
    let listing = format!(
        r#"{{"sha":"c0ffee","siblings":[{{"rfilename":"README.md","size":10}},{},{}]}}"#,
        entry("Model-Q4_K.gguf", &small),
        entry("Model-Q8_0.gguf", &large)
    );
    let (s, l, st, sd) = (small.clone(), large.clone(), stall.clone(), stalled.clone());
    let server = serve(move |req: &Request| {
        let file = match req.path.as_str() {
            "/api/models/org/Model-GGUF/revision/main?blobs=true" => {
                return Response::json(&listing);
            }
            "/org/Model-GGUF/resolve/c0ffee/Model-Q4_K.gguf" => &s,
            "/org/Model-GGUF/resolve/c0ffee/Model-Q8_0.gguf" => &l,
            _ => return Response::status(404),
        };
        let len = file.len();
        let range = req
            .header("range")
            .and_then(|r| r.strip_prefix("bytes="))
            .map(|r| {
                let (a, b) = r.split_once('-').unwrap_or((r, ""));
                (a.parse::<usize>().unwrap_or(0), b.parse::<usize>().ok())
            });
        match range {
            Some((start, _)) if start >= len => {
                Response::status(416).header("content-range", format!("bytes */{len}"))
            }
            Some((start, end)) => {
                let end = end.unwrap_or(len - 1).min(len - 1);
                Response::new(206, file[start..=end].to_vec())
                    .header("content-range", format!("bytes {start}-{end}/{len}"))
            }
            None => {
                let mut r = Response::new(200, file.to_vec());
                if let Some(n) = *st.lock().unwrap() {
                    let flag = sd.clone();
                    r.stall_after = Some(n);
                    r.on_stall = Some(Arc::new(move || flag.store(true, Ordering::SeqCst)));
                }
                r
            }
        }
    })
    .await;
    FakeHub {
        server,
        small,
        large,
        stall,
        stalled,
    }
}
