//! Request bodies on the ChatGPT plan route (L-01) and refusals kept in a store (L-02),
//! against a scripted server on 127.0.0.1 that, like the route, refuses an uncompressed
//! body over 1 MiB and decodes zstd.
//!
//! - A 1.4 MB conversation goes out zstd-compressed and decodes to the same JSON bytes.
//! - A body under the threshold is byte for byte what `build_body` gives, with no
//!   `content-encoding`.
//! - A refused encoding is remembered and the body sent plain, once.
//! - A body still over 1 MiB, or an HTTP 413, is `BodyTooLarge`.
//! - `body_encoding = "none"` never compresses.
//! - A field one provider value saw refused is left out by a new one over the same store.

use async_trait::async_trait;
use low_providers::auth::{AuthError, TokenSource};
use low_providers::http::Secret;
use low_providers::responses::{
    BODY_LIMIT, BodyEncoding, BodyOptions, COMPRESS_OVER, FIELD_ENCODING, OpenAiResponses,
    ROUTE_WIDE, build_body,
};
use low_providers::{CancellationToken, ChatRequest, Provider, ProviderError, Refusals, collect};
use low_types::{ContentBlock, Message, ResultPart, Role, StreamEvent};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct Token;

#[async_trait]
impl TokenSource for Token {
    async fn token(&self) -> Result<Secret, AuthError> {
        Ok(Secret::new("tok-1"))
    }

    async fn rejected(&self, _: &Secret) -> Result<Secret, AuthError> {
        Ok(Secret::new("tok-1"))
    }
}

const OK_STREAM: &str = "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"model\":\"gpt-6-luna\"}}\n\n\
event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Done.\"}]}}\n\n\
event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":10,\"output_tokens\":1}}}\n\n";

/// A request as the server saw it: the head, the raw body and the body decoded.
#[derive(Clone, Debug)]
struct Seen {
    head: String,
    raw: Vec<u8>,
    decoded: Vec<u8>,
}

impl Seen {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    }
}

/// How the server treats a compressed body.
#[derive(Clone, Copy, PartialEq)]
enum Zstd {
    Decode,
    /// 415, as a route that does not take the encoding might answer.
    Refuse,
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn unzstd(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut dec = ruzstd::decoding::StreamingDecoder::new(b).unwrap();
    std::io::Read::read_to_end(&mut dec, &mut out).unwrap();
    out
}

/// Answer up to `n` requests as the plan route would: a plain body over 1 MiB is a 413,
/// a compressed one is decoded (or refused), anything else streams `OK_STREAM`.
async fn serve(n: usize, zstd: Zstd) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        for _ in 0..n {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut req = Vec::new();
            let mut buf = vec![0u8; 256 * 1024];
            let (head, raw) = loop {
                let n = sock.read(&mut buf).await.unwrap();
                req.extend_from_slice(&buf[..n]);
                if let Some(pos) = find(&req, b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&req[..pos]).into_owned();
                    let len = head
                        .to_ascii_lowercase()
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:").map(str::to_string))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if req.len() >= pos + 4 + len {
                        break (head, req[pos + 4..pos + 4 + len].to_vec());
                    }
                }
                if n == 0 {
                    break (String::from_utf8_lossy(&req).into_owned(), Vec::new());
                }
            };
            let mut seen = Seen {
                head,
                raw: raw.clone(),
                decoded: raw.clone(),
            };
            let compressed = seen.header("content-encoding").as_deref() == Some("zstd");
            let (status, body) = if compressed && zstd == Zstd::Refuse {
                (
                    "415 Unsupported Media Type",
                    r#"{"error":{"message":"Unsupported content-encoding"}}"#.to_string(),
                )
            } else if !compressed && raw.len() as u64 > BODY_LIMIT {
                (
                    "413 Payload Too Large",
                    r#"{"error":{"message":"request too large"}}"#.to_string(),
                )
            } else {
                if compressed {
                    seen.decoded = unzstd(&raw);
                }
                ("200 OK", OK_STREAM.to_string())
            };
            log.lock().unwrap().push(seen);
            let ctype = if status.starts_with("200") {
                "text/event-stream"
            } else {
                "application/json"
            };
            let out = format!(
                "HTTP/1.1 {status}\r\nconnection: close\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(out.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    (format!("http://{addr}/v1"), seen)
}

/// A conversation of about `bytes` bytes of JSON: tool reads of source-like text.
fn conversation(bytes: usize) -> ChatRequest {
    let file: String = (0..)
        .map(|i| format!("fn step_{i}(x: u32) -> u32 {{ x.wrapping_mul({i}) ^ 0x5bd1 }}\n"))
        .take_while({
            let mut n = 0;
            move |l: &String| {
                n += l.len();
                n < 30_000
            }
        })
        .collect();
    let mut messages = vec![Message::user_text("Read every file and fix the parser.")];
    let mut i = 0;
    while serde_json::to_vec(&messages).unwrap().len() < bytes {
        let id = format!("call_{i}");
        messages.push(Message::new(
            Role::Assistant,
            vec![ContentBlock::ToolUse {
                id: id.clone(),
                name: "read".into(),
                input: serde_json::json!({"path": format!("src/f{i}.rs")}),
                raw: None,
            }],
        ));
        messages.push(Message::new(
            Role::User,
            vec![ContentBlock::ToolResult {
                tool_use_id: id,
                content: vec![ResultPart::text(format!("// f{i}.rs\n{file}"))],
                is_error: false,
            }],
        ));
        i += 1;
    }
    let mut r = ChatRequest::simple("gpt-6-luna", messages);
    r.set_system("You are LOW.", "Working in a project.");
    r
}

/// The body `p` builds for `req`, as JSON bytes (the plan route's options).
fn plan_json(req: &ChatRequest) -> Vec<u8> {
    let opts = BodyOptions {
        cache_options: false,
        cache_breakpoints: false,
        configuration_update: false,
        ..BodyOptions::default()
    };
    serde_json::to_vec(&build_body(req, &opts)).unwrap()
}

fn plan(base: &str) -> OpenAiResponses {
    OpenAiResponses::plan_route("chatgpt", base, Arc::new(Token))
}

async fn run(p: &OpenAiResponses, req: ChatRequest) -> Result<Vec<String>, ProviderError> {
    let stream = p.stream(req, CancellationToken::new()).await?;
    let mut notes = Vec::new();
    let mut stream = stream;
    use futures_util::StreamExt;
    while let Some(ev) = stream.next().await {
        if let StreamEvent::Finished { notes: n, .. } = ev? {
            notes = n.into_iter().map(|n| n.text).collect();
        }
    }
    Ok(notes)
}

#[tokio::test]
async fn a_1_4_mb_conversation_goes_out_compressed_and_decodes_to_the_same_json() {
    let req = conversation(1_400_000);
    let json = plan_json(&req);
    assert!(json.len() as u64 > BODY_LIMIT, "{}", json.len());
    let (base, seen) = serve(1, Zstd::Decode).await;
    let p = plan(&base);
    let (msg, ..) = collect(p.stream(req, CancellationToken::new()).await.unwrap())
        .await
        .unwrap();
    assert_eq!(msg.text(), "Done.");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "one request");
    let r = &seen[0];
    assert_eq!(r.header("content-encoding").as_deref(), Some("zstd"));
    assert_eq!(
        r.header("content-type").as_deref(),
        Some("application/json")
    );
    assert!((r.raw.len() as u64) < BODY_LIMIT, "{}", r.raw.len());
    assert_eq!(
        r.decoded, json,
        "the decoded body is the same JSON, byte for byte"
    );
    // Nothing of another client's: only LOW's own headers.
    let head = r.head.to_ascii_lowercase();
    assert!(!head.contains("originator") && !head.contains("codex"));
    assert!(!head.contains("chatgpt-account-id"));
}

#[tokio::test]
async fn a_body_under_the_threshold_is_sent_as_before() {
    let req = conversation(200_000);
    let json = plan_json(&req);
    assert!(json.len() < COMPRESS_OVER);
    let (base, seen) = serve(1, Zstd::Decode).await;
    run(&plan(&base), req).await.unwrap();
    let r = &seen.lock().unwrap()[0];
    assert!(r.header("content-encoding").is_none());
    assert_eq!(r.raw, json);
}

/// A shared in-memory store, as `FileRefusals` over one file is for two processes.
#[derive(Default)]
struct Memory(Mutex<BTreeSet<(String, String, String)>>);

impl Refusals for Memory {
    fn load(&self, provider: &str, model: &str) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, m, _)| p == provider && m == model)
            .map(|(_, _, f)| f.clone())
            .collect()
    }

    fn remember(&self, provider: &str, model: &str, field: &str) {
        self.0
            .lock()
            .unwrap()
            .insert((provider.into(), model.into(), field.into()));
    }
}

#[tokio::test]
async fn a_refused_encoding_is_remembered_and_the_body_sent_plain_once() {
    let req = conversation(900_000);
    let json = plan_json(&req);
    assert!(json.len() > COMPRESS_OVER && (json.len() as u64) < BODY_LIMIT);
    let store = Arc::new(Memory::default());
    let (base, seen) = serve(3, Zstd::Refuse).await;
    let p = plan(&base).with_refusals(store.clone());
    let notes = run(&p, req.clone()).await.unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("compressed"), "{notes:?}");
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].header("content-encoding").as_deref(), Some("zstd"));
        assert!(seen[1].header("content-encoding").is_none());
        assert_eq!(seen[1].raw, json);
    }
    assert_eq!(store.load("chatgpt", ROUTE_WIDE), [FIELD_ENCODING]);
    // A new provider value over the same store sends plain from its first request.
    let again = plan(&base).with_refusals(store.clone());
    assert!(run(&again, req).await.unwrap().is_empty());
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen[2].header("content-encoding").is_none());
}

#[tokio::test]
async fn a_body_too_large_once_plain_is_not_sent() {
    // The encoding refused: the 1.4 MB body cannot go plain, so no second request.
    let (base, seen) = serve(2, Zstd::Refuse).await;
    let p = plan(&base);
    let e = run(&p, conversation(1_400_000)).await.unwrap_err();
    assert!(
        matches!(e, ProviderError::BodyTooLarge { bytes, limit } if bytes > limit && limit == BODY_LIMIT),
        "{e:?}"
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn body_encoding_none_never_compresses() {
    let (base, seen) = serve(1, Zstd::Decode).await;
    let p = plan(&base).with_body_encoding(BodyEncoding::None);
    let req = conversation(900_000);
    run(&p, req.clone()).await.unwrap();
    {
        let seen = seen.lock().unwrap();
        assert!(seen[0].header("content-encoding").is_none());
        assert_eq!(seen[0].raw, plan_json(&req));
    }
    // Over the limit plain: refused before any request.
    let e = run(&p, conversation(1_400_000)).await.unwrap_err();
    assert!(matches!(e, ProviderError::BodyTooLarge { .. }), "{e:?}");
    assert_eq!(seen.lock().unwrap().len(), 1);
}

/// Text zstd cannot shrink much: hex of a pseudo-random sequence.
fn noise(len: usize) -> String {
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut s = String::with_capacity(len);
    while s.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.push_str(&format!("{x:016x}"));
    }
    s
}

#[tokio::test]
async fn a_body_still_over_the_limit_compressed_is_not_sent() {
    let (base, seen) = serve(1, Zstd::Decode).await;
    let req = ChatRequest::simple("gpt-6-luna", vec![Message::user_text(noise(2_600_000))]);
    let e = run(&plan(&base), req).await.unwrap_err();
    assert!(
        matches!(e, ProviderError::BodyTooLarge { bytes, .. } if bytes > BODY_LIMIT),
        "{e:?}"
    );
    assert!(seen.lock().unwrap().is_empty(), "no request");
}

#[tokio::test]
async fn a_413_is_body_too_large() {
    // Not the plan route: nothing compressed or checked before sending.
    let (base, seen) = serve(1, Zstd::Decode).await;
    let p = OpenAiResponses::new("chatgpt", &base, Arc::new(Token));
    let e = run(&p, conversation(1_400_000)).await.unwrap_err();
    assert!(matches!(e, ProviderError::BodyTooLarge { .. }), "{e:?}");
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_field_one_provider_saw_refused_is_left_out_by_a_new_one() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let log = bodies.clone();
    tokio::spawn(async move {
        for i in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            let body = loop {
                let n = sock.read(&mut buf).await.unwrap();
                req.extend_from_slice(&buf[..n]);
                if let Some(pos) = find(&req, b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&req[..pos]).to_ascii_lowercase();
                    let len: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    if req.len() >= pos + 4 + len {
                        break req[pos + 4..pos + 4 + len].to_vec();
                    }
                }
            };
            log.lock()
                .unwrap()
                .push(serde_json::from_slice(&body).unwrap());
            let (status, ctype, text) = if i == 0 {
                (
                    "400 Bad Request",
                    "application/json",
                    r#"{"error":{"code":"unknown_parameter","message":"Unknown parameter: 'include'.","param":"include"}}"#,
                )
            } else {
                ("200 OK", "text/event-stream", OK_STREAM)
            };
            let out = format!(
                "HTTP/1.1 {status}\r\nconnection: close\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\n\r\n{text}",
                text.len()
            );
            let _ = sock.write_all(out.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    let base = format!("http://{addr}/v1");
    let store = Arc::new(Memory::default());
    let hello = || ChatRequest::simple("gpt-6-luna", vec![Message::user_text("hi")]);
    let first = plan(&base).with_refusals(store.clone());
    assert_eq!(run(&first, hello()).await.unwrap().len(), 1);
    assert_eq!(store.load("chatgpt", "gpt-6-luna"), ["include"]);
    // A new provider value (a later process) leaves it out from its first request.
    let second = plan(&base).with_refusals(store.clone());
    assert!(run(&second, hello()).await.unwrap().is_empty());
    let bodies = bodies.lock().unwrap();
    assert_eq!(bodies.len(), 3);
    assert!(bodies[0].get("include").is_some());
    assert!(bodies[1].get("include").is_none());
    assert!(
        bodies[2].get("include").is_none(),
        "honoured by the new one"
    );
    // Another model is not affected by what this one refused.
    assert!(store.load("chatgpt", "gpt-6.2-sol").is_empty());
}
