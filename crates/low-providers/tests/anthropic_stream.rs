//! Anthropic adapter against a local fake Messages API.

use low_providers::anthropic::Anthropic;
use low_providers::http::Secret;
use low_providers::{CancellationToken, ChatRequest, Provider, collect};
use low_types::{Message, StopReason};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn serve(body: String) -> (String, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = Vec::new();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let n = sock.read(&mut buf).await.unwrap();
            req.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&req).to_string();
            if let Some(pos) = text.find("\r\n\r\n") {
                let len = text[..pos]
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                if req.len() >= pos + 4 + len {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        let resp = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{body}"
        );
        for chunk in resp.as_bytes().chunks(11) {
            sock.write_all(chunk).await.unwrap();
        }
        String::from_utf8_lossy(&req).into_owned()
    });
    (format!("http://{addr}"), handle)
}

#[tokio::test]
async fn streams_a_claude_reply_with_the_right_headers() {
    let events = [
        ("message_start", r#"{"type":"message_start","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":12,"cache_read_input_tokens":3000,"cache_creation_input_tokens":0,"output_tokens":1}}}"#),
        ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#),
        ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Simple."}}"#),
        ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig=="}}"#),
        ("content_block_stop", r#"{"type":"content_block_stop","index":0}"#),
        ("content_block_start", r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#),
        ("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hello from Claude ✓"}}"#),
        ("content_block_stop", r#"{"type":"content_block_stop","index":1}"#),
        ("ping", r#"{"type":"ping"}"#),
        ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":20}}"#),
        ("message_stop", r#"{"type":"message_stop"}"#),
    ]
    .iter()
    .map(|(e, d)| format!("event: {e}\ndata: {d}\n\n"))
    .collect::<String>();
    let (url, server) = serve(events).await;
    let p = Anthropic::new("anthropic", Secret::new("sk-ant-test"), Some(&url), true);
    let stream = p
        .stream(
            ChatRequest::simple("claude-opus-5-5", vec![Message::user_text("hi")]),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let (msg, stop, usage, _) = collect(stream).await.unwrap();
    assert_eq!(msg.text(), "Hello from Claude ✓");
    assert_eq!(msg.thinking(), "Simple.");
    assert_eq!(stop, StopReason::EndTurn);
    assert_eq!(usage.cache_read, 3000);
    assert_eq!(usage.output, 20);
    let req = server.await.unwrap().to_ascii_lowercase();
    assert!(req.starts_with("post /v1/messages "));
    assert!(req.contains("anthropic-version: 2026-10-21"));
    assert!(req.contains("anthropic-beta: server-side-fallback-2026-07-01"));
    assert!(req.contains("x-api-key: sk-ant-test"));
    assert!(req.contains("\"fallbacks\":\"default\""));
    assert!(!req.contains("\"temperature\""));
}
