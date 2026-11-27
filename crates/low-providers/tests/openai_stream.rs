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
