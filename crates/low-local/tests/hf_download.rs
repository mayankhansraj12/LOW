//! Downloads against a hand-rolled Hugging Face server: listing, header probe, resume after
//! an interruption, checksum failure, and a server that ignores `Range`.

use low_local::gguf::builder::{Builder, V};
use low_local::hf::{self, Hub, Progress};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    /// Answer every download with the whole file (status 200).
    IgnoreRange,
    /// Flip the last byte of the file.
    Corrupt,
    /// Close the connection after this many body bytes of a full download.
    DropAfter(usize),
}

#[derive(Clone, Debug)]
struct Seen {
    path: String,
    range: Option<String>,
    auth: Option<String>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn model_bytes() -> Vec<u8> {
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
        .tensor("blk.0.attn_q.weight", &[256, 256], 0, 65_536)
        .build();
    // Make the weights non-zero so truncation and corruption are visible.
    let n = data.len();
    for (i, b) in data[n - 1000..].iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    data
}

async fn serve(model: Arc<Vec<u8>>, mode: Mode, seen: Arc<Mutex<Vec<Seen>>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let sha = hex(&Sha256::digest(&model[..]));
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let (model, seen, sha) = (model.clone(), seen.clone(), sha.clone());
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
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                let header = |name: &str| {
                    head.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
                    })
                };
                let range = header("range");
                seen.lock().unwrap().push(Seen {
                    path: path.clone(),
                    range: range.clone(),
                    auth: header("authorization"),
                });
                let len = model.len();
                let (status, extra, body) = if path
                    == "/api/models/org/Model-GGUF/revision/main?blobs=true"
                {
                    let json = format!(
                        r#"{{"sha":"c0ffee","siblings":[{{"rfilename":"README.md","size":10}},{{"rfilename":"Model-Q4_K.gguf","size":{len},"lfs":{{"sha256":"{sha}","size":{len}}}}}]}}"#
                    );
                    (
                        "200 OK",
                        "content-type: application/json\r\n".to_string(),
                        json.into_bytes(),
                    )
                } else if path == "/org/Model-GGUF/resolve/c0ffee/Model-Q4_K.gguf" {
                    let mut data = (*model).clone();
                    if mode == Mode::Corrupt {
                        data[len - 1] ^= 0xff;
                    }
                    let spec = range.as_deref().and_then(|r| r.strip_prefix("bytes="));
                    let start = spec
                        .and_then(|r| r.split('-').next())
                        .and_then(|s| s.parse::<usize>().ok());
                    let end = spec
                        .and_then(|r| r.split('-').nth(1))
                        .and_then(|s| s.parse::<usize>().ok());
                    match start {
                        Some(s) if mode != Mode::IgnoreRange && s < len => {
                            let e = end.unwrap_or(len - 1).min(len - 1);
                            (
                                "206 Partial Content",
                                format!("content-range: bytes {s}-{e}/{len}\r\n"),
                                data[s..=e].to_vec(),
                            )
                        }
                        Some(_) if mode != Mode::IgnoreRange => (
                            "416 Range Not Satisfiable",
                            format!("content-range: bytes */{len}\r\n"),
                            Vec::new(),
                        ),
                        _ => ("200 OK", String::new(), data),
                    }
                } else {
                    ("404 Not Found", String::new(), b"not found".to_vec())
                };
                let declared = body.len();
                let body = match mode {
                    Mode::DropAfter(n) if path.contains("/resolve/") && range.is_none() => {
                        body[..n.min(body.len())].to_vec()
                    }
                    _ => body,
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\n{extra}content-length: {declared}\r\nconnection: close\r\n\r\n"
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.write_all(&body).await;
                let _ = sock.flush().await;
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("low-hf-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn part_of(root: &Path) -> PathBuf {
    root.join("Model-Q4_K.gguf.part")
}

async fn listing(hub: &Hub) -> (String, hf::RepoFile) {
    let l = hub.list("org/Model-GGUF", "main").await.unwrap();
    let c = hf::candidates(&l.files);
    assert_eq!(c.len(), 1, "README is not a model");
    (l.commit.unwrap(), c[0].first().clone())
}

#[tokio::test]
async fn lists_reads_the_header_and_downloads() {
    let model = Arc::new(model_bytes());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = serve(model.clone(), Mode::Normal, seen.clone()).await;
    let mut hub = Hub::new(&base, Some("hf_test_token".into()));
    hub.header_window = 1024; // force the header read to grow
    let (commit, file) = listing(&hub).await;
    assert_eq!(commit, "c0ffee");
    assert_eq!(file.size, model.len() as u64);

    let meta = hub.header("org/Model-GGUF", &commit, &file).await.unwrap();
    assert_eq!(meta.arch(), "llama");
    assert_eq!(meta.tensors.len(), 2);
    let ranged = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.range.is_some())
        .count();
    assert!(ranged >= 2, "header read should grow its window ({ranged})");

    let root = scratch("fresh");
    let mut events = Vec::new();
    let got = hub
        .download("org/Model-GGUF", &commit, &file, &root, &mut |p| {
            events.push(p)
        })
        .await
        .unwrap();
    assert!(!got.reused);
    assert_eq!(got.fetched, model.len() as u64);
    assert_eq!(std::fs::read(&got.path).unwrap(), *model);
    assert!(!part_of(&root).exists());
    assert!(!root.join("Model-Q4_K.gguf.part.id").exists());
    let total = model.len() as u64;
    assert_eq!(events.last(), Some(&Progress::Bytes { done: total, total }));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|s| s.auth.as_deref() == Some("Bearer hf_test_token")),
        "every request carries the token"
    );

    // A second pull finds the finished file and fetches nothing.
    let again = hub
        .download("org/Model-GGUF", &commit, &file, &root, &mut |_| {})
        .await
        .unwrap();
    assert!(again.reused);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn resumes_an_interrupted_download() {
    let model = Arc::new(model_bytes());
    let cut = model.len() / 3;
    let root = scratch("resume");

    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = serve(model.clone(), Mode::DropAfter(cut), seen.clone()).await;
    let hub = Hub::new(&base, None);
    let (commit, file) = listing(&hub).await;
    let e = hub
        .download("org/Model-GGUF", &commit, &file, &root, &mut |_| {})
        .await
        .unwrap_err();
    assert!(e.to_string().contains("resume"), "{e}");
    let have = std::fs::metadata(part_of(&root)).unwrap().len() as usize;
    assert!(have > 0 && have <= cut, "kept {have} of {cut} bytes");

    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = serve(model.clone(), Mode::Normal, seen.clone()).await;
    let hub = Hub::new(&base, None);
    let mut events = Vec::new();
    let got = hub
        .download("org/Model-GGUF", &commit, &file, &root, &mut |p| {
            events.push(p)
        })
        .await
        .unwrap();
    assert_eq!(std::fs::read(&got.path).unwrap(), *model);
    assert_eq!(got.fetched as usize, model.len() - have);
    assert!(events.contains(&Progress::Checking { bytes: have as u64 }));
    let ranges: Vec<Option<String>> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| s.range.clone())
        .collect();
    assert_eq!(ranges, [Some(format!("bytes={have}-"))]);
    assert!(seen.lock().unwrap()[0].path.contains("/resolve/c0ffee/"));
    assert!(seen.lock().unwrap().iter().all(|s| s.auth.is_none()));
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn discards_a_corrupt_download() {
    let model = Arc::new(model_bytes());
    let root = scratch("corrupt");
    let base = serve(
        model.clone(),
        Mode::Corrupt,
        Arc::new(Mutex::new(Vec::new())),
    )
    .await;
    let hub = Hub::new(&base, None);
    let (commit, file) = listing(&hub).await;
    let e = hub
        .download("org/Model-GGUF", &commit, &file, &root, &mut |_| {})
        .await
        .unwrap_err();
    assert!(e.to_string().contains("checksum"), "{e}");
    assert!(!part_of(&root).exists());
    assert!(!root.join("Model-Q4_K.gguf").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn starts_over_when_range_is_ignored_or_the_file_changed() {
    let model = Arc::new(model_bytes());
    let root = scratch("restart");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = serve(model.clone(), Mode::IgnoreRange, seen.clone()).await;
    let hub = Hub::new(&base, None);
    let (commit, file) = listing(&hub).await;

    // A partial file of the same version, but the server answers with the whole file.
    std::fs::write(part_of(&root), vec![7u8; 5000]).unwrap();
    std::fs::write(
        root.join("Model-Q4_K.gguf.part.id"),
        file.sha256.clone().unwrap(),
    )
    .unwrap();
    let got = hub
        .download("org/Model-GGUF", &commit, &file, &root, &mut |_| {})
        .await
        .unwrap();
    assert_eq!(std::fs::read(&got.path).unwrap(), *model);
    std::fs::remove_file(&got.path).unwrap();

    // A partial file from another version is thrown away before asking for a range.
    seen.lock().unwrap().clear();
    std::fs::write(part_of(&root), vec![7u8; 5000]).unwrap();
    std::fs::write(root.join("Model-Q4_K.gguf.part.id"), "another-version").unwrap();
    let got = hub
        .download("org/Model-GGUF", &commit, &file, &root, &mut |_| {})
        .await
        .unwrap();
    assert_eq!(std::fs::read(&got.path).unwrap(), *model);
    assert!(seen.lock().unwrap().iter().all(|s| s.range.is_none()));
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn explains_missing_repos() {
    let base = serve(
        Arc::new(model_bytes()),
        Mode::Normal,
        Arc::new(Mutex::new(Vec::new())),
    )
    .await;
    let e = Hub::new(&base, None)
        .list("org/Missing", "main")
        .await
        .unwrap_err();
    assert!(e.to_string().contains("org/Missing"), "{e}");
}
