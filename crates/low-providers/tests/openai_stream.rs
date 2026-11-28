//! End-to-end streaming against a hand-rolled HTTP server (no real model needed).

use low_providers::openai_chat::{Dialect, OpenAiCompat};
use low_providers::{CancellationToken, ChatRequest, Provider, ProviderError, collect};
use low_types::{Message, StopReason};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Serve one HTTP response, written in tiny chunks; returns the base URL and the raw request.
async fn serve_once(
    status: &str,
    content_type: &str,
    body: String,
) -> (String, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncache-control: no-cache\r\nconnection: close\r\n\r\n"
    );
    let handle = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = Vec::new();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let n = sock.read(&mut buf).await.unwrap();
            req.extend_from_slice(&buf[..n]);
            if let Some(pos) = find(&req, b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&req[..pos]).to_ascii_lowercase();
                let len = headers
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if req.len() >= pos + 4 + len {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        let resp = format!("{head}{body}");
        for chunk in resp.as_bytes().chunks(7) {
            sock.write_all(chunk).await.unwrap();
            sock.flush().await.unwrap();
        }
        String::from_utf8_lossy(&req).into_owned()
    });
    (format!("http://{addr}/v1"), handle)
}

#[tokio::test]
async fn streams_llama_server_reply_end_to_end() {
    let sse = [
        r#"{"choices":[{"delta":{"role":"assistant","reasoning_content":"Short "}}],"model":"bonsai"}"#,
        r#"{"choices":[{"delta":{"reasoning_content":"plan."}}]}"#,
        r#"{"choices":[{"delta":{"content":"Héllo"}}]}"#,
        r#"{"choices":[{"delta":{"content":" there ✓"},"finish_reason":"stop"}],"timings":{"cache_n":1399,"prompt_n":4,"prompt_ms":40.0,"predicted_n":5,"predicted_ms":400.0}}"#,
    ]
    .iter()
    .map(|c| format!("data: {c}\n\n"))
    .collect::<String>()
        + "data: [DONE]\n\n";
    let (url, server) = serve_once("200 OK", "text/event-stream", sse).await;
    let p = OpenAiCompat::new("local", &url, None, Dialect::LlamaServer);
    let stream = p
        .stream(
            ChatRequest::simple("bonsai", vec![Message::user_text("hi")]),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let (msg, stop, usage, timings) = collect(stream).await.unwrap();
    assert_eq!(msg.thinking(), "Short plan.");
    assert_eq!(msg.text(), "Héllo there ✓");
    assert_eq!(stop, StopReason::EndTurn);
    assert_eq!(usage.cache_read, 1399);
    assert_eq!(timings.unwrap().predicted_n, 5);

    let raw_request = server.await.unwrap();
    assert!(
        raw_request.contains("\"cache_prompt\":true"),
        "{raw_request}"
    );
    assert!(raw_request.starts_with("POST /v1/chat/completions"));
}

#[tokio::test]
async fn context_overflow_is_reported_as_such() {
    let body = r#"{"error":{"code":400,"message":"request (70000 tokens) exceeds the available context size (65536 tokens)","type":"exceed_context_size_error"}}"#;
    let (url, _server) = serve_once("400 Bad Request", "application/json", body.to_string()).await;
    let p = OpenAiCompat::new("local", &url, None, Dialect::LlamaServer);
    let err = match p
        .stream(
            ChatRequest::simple("m", vec![Message::user_text("x")]),
            CancellationToken::new(),
        )
        .await
    {
        Err(e) => e,
        Ok(_) => panic!("expected an error"),
    };
    assert!(matches!(err, ProviderError::ContextOverflow(m) if m.contains("exceeds")));
}

#[tokio::test]
async fn configured_headers_and_key_are_sent() {
    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let (url, server) = serve_once("200 OK", "text/event-stream", sse.to_string()).await;
    let mut p = OpenAiCompat::new(
        "lab",
        &url,
        Some(low_providers::http::Secret::new("sk-lab")),
        Dialect::Generic,
    );
    p.set_headers([("X-Team".to_string(), "research".to_string())]);
    let stream = p
        .stream(
            ChatRequest::simple("m", vec![Message::user_text("hi")]),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let (msg, _, _, _) = collect(stream).await.unwrap();
    assert_eq!(msg.text(), "ok");
    let raw = server.await.unwrap().to_ascii_lowercase();
    assert!(raw.contains("x-team: research"), "{raw}");
    assert!(raw.contains("authorization: bearer sk-lab"), "{raw}");
}

/// Serve the given (status, body) answers in order, one per connection; returns the base
/// URL and the request bodies as they arrived.
async fn serve_many(
    replies: Vec<(&'static str, &'static str, String)>,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        for (status, content_type, body) in replies {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = Vec::new();
            let mut buf = vec![0u8; 16 * 1024];
            let got = loop {
                let n = sock.read(&mut buf).await.unwrap();
                req.extend_from_slice(&buf[..n]);
                if let Some(pos) = find(&req, b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&req[..pos]).to_ascii_lowercase();
                    let len = headers
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if req.len() >= pos + 4 + len {
                        break String::from_utf8_lossy(&req[pos + 4..pos + 4 + len]).into_owned();
                    }
                }
                if n == 0 {
                    break String::new();
                }
            };
            log.lock().unwrap().push(got);
            let resp = format!(
                "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    (format!("http://{addr}/v1"), seen)
}

fn ok_sse() -> (&'static str, &'static str, String) {
    (
        "200 OK",
        "text/event-stream",
        "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":1500,\"completion_tokens\":1,\"prompt_tokens_details\":{\"cached_tokens\":1280}}}\n\ndata: [DONE]\n\n".to_string(),
    )
}

fn keyed(session: &str) -> ChatRequest {
    let mut r = ChatRequest::simple("gpt-6.2", vec![Message::user_text("hi")]);
    r.cache_key = Some(low_providers::cache_key(session));
    r
}

#[tokio::test]
async fn openai_gets_the_cache_key_and_drops_it_once_refused() {
    let refusal = (
        "400 Bad Request",
        "application/json",
        r#"{"error":{"message":"Unknown parameter: 'prompt_cache_key'.","type":"invalid_request_error","param":"prompt_cache_key","code":"unknown_parameter"}}"#.to_string(),
    );
    let (url, seen) = serve_many(vec![refusal.clone(), ok_sse(), ok_sse(), refusal]).await;
    let p = OpenAiCompat::new(
        "openai",
        &url,
        Some(low_providers::http::Secret::new("sk-test")),
        Dialect::OpenAi,
    );
    let c = CancellationToken::new();
    let mut stream = p.stream(keyed("s-1"), c.clone()).await.unwrap();
    let mut notes = Vec::new();
    let mut cached = 0;
    use futures_util::StreamExt;
    while let Some(ev) = stream.next().await {
        if let low_types::StreamEvent::Finished {
            notes: n, usage, ..
        } = ev.unwrap()
        {
            notes = n;
            cached = usage.cache_read;
        }
    }
    assert_eq!(cached, 1280, "cached tokens are read");
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].text.contains("`prompt_cache_key`"),
        "{:?}",
        notes[0]
    );
    let _ = collect(p.stream(keyed("s-1"), c.clone()).await.unwrap()).await;
    // Refused again with the key already left out: an error, not another retry.
    assert!(p.stream(keyed("s-1"), c).await.is_err());

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    let first: serde_json::Value = serde_json::from_str(&seen[0]).unwrap();
    assert_eq!(first["prompt_cache_key"], low_providers::cache_key("s-1"));
    for b in &seen[1..] {
        assert!(!b.contains("prompt_cache_key"), "{b}");
    }
}

#[tokio::test]
async fn other_servers_never_get_the_cache_key() {
    for dialect in [
        Dialect::LlamaServer,
        Dialect::Ollama,
        Dialect::OpenRouter,
        Dialect::Generic,
    ] {
        let (url, seen) = serve_many(vec![ok_sse()]).await;
        let p = OpenAiCompat::new("lab", &url, None, dialect);
        let s = p
            .stream(keyed("s-1"), CancellationToken::new())
            .await
            .unwrap();
        let _ = collect(s).await.unwrap();
        let body = seen.lock().unwrap()[0].clone();
        assert!(!body.contains("prompt_cache_key"), "{dialect:?}: {body}");
    }
}
