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

#[test]
fn a_web_search_keeps_its_streamed_input_and_its_result_for_replay() {
    use low_providers::anthropic::AnthropicStream;
    use low_types::{ContentBlock, ProviderKind, StreamEvent};
    use serde_json::{Value, json};
    let mut st = AnthropicStream::new("claude-opus-5-5");
    let mut out = Vec::new();
    for e in [
        json!({"type": "message_start", "message": {"model": "claude-opus-5-5", "usage": {"input_tokens": 5, "output_tokens": 0}}}),
        json!({"type": "content_block_start", "index": 0, "content_block":
            {"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search", "input": {}}}),
        json!({"type": "content_block_delta", "index": 0, "delta":
            {"type": "input_json_delta", "partial_json": "{\"query\": \"rust "}}),
        json!({"type": "content_block_delta", "index": 0, "delta":
            {"type": "input_json_delta", "partial_json": "parsers\"}"}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "content_block_start", "index": 1, "content_block":
            {"type": "web_search_tool_result", "tool_use_id": "srvtoolu_1",
             "content": [{"type": "web_search_result", "url": "https://example.com", "title": "E", "encrypted_content": "enc"}]}}),
        json!({"type": "content_block_start", "index": 2, "content_block":
            {"type": "web_search_tool_result", "tool_use_id": "srvtoolu_2",
             "content": {"type": "web_search_tool_result_error", "error_code": "max_uses_exceeded"}}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "pause_turn"}, "usage": {"output_tokens": 3}}),
    ] {
        st.on_event(&e, &mut out).unwrap();
    }
    st.finish(&mut out);
    let raws: Vec<Value> = out
        .iter()
        .filter_map(|e| match e {
            StreamEvent::BlockStop {
                block:
                    ContentBlock::Opaque {
                        origin: ProviderKind::Anthropic,
                        raw,
                    },
                ..
            } => Some(serde_json::from_str(raw).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(raws.len(), 3);
    assert_eq!(raws[0]["type"], "server_tool_use");
    assert_eq!(raws[0]["input"], json!({"query": "rust parsers"}));
    assert_eq!(raws[1]["content"][0]["url"], "https://example.com");
    match out.last().unwrap() {
        StreamEvent::Finished { stop, notes, .. } => {
            assert_eq!(*stop, StopReason::PauseTurn);
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].text, "Web search failed (max_uses_exceeded).");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn cited_pages_are_told_once_before_the_end_and_the_text_stays_plain() {
    use low_providers::anthropic::AnthropicStream;
    use low_types::{ContentBlock, StreamEvent};
    use serde_json::json;
    let mut st = AnthropicStream::new("claude-opus-5-5");
    let mut out = Vec::new();
    let cite = |url: &str, title: &str| {
        json!({"type": "web_search_result_location", "url": url, "title": title,
            "cited_text": "…", "encrypted_index": "x"})
    };
    for e in [
        json!({"type": "message_start", "message": {"model": "claude-opus-5-5", "usage": {"input_tokens": 5, "output_tokens": 0}}}),
        json!({"type": "content_block_start", "index": 0, "content_block":
            {"type": "text", "text": "", "citations": [cite("https://a.example/x", "A")]}}),
        json!({"type": "content_block_delta", "index": 0, "delta":
            {"type": "citations_delta", "citation": cite("https://b.example/y", "B")}}),
        json!({"type": "content_block_delta", "index": 0, "delta":
            {"type": "text_delta", "text": "Cited."}}),
        json!({"type": "content_block_delta", "index": 0, "delta":
            {"type": "citations_delta", "citation": cite("https://a.example/x", "A again")}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 3}}),
    ] {
        st.on_event(&e, &mut out).unwrap();
    }
    st.finish(&mut out);
    let n = out.len();
    match &out[n - 2] {
        StreamEvent::Sources { sources } => {
            let urls: Vec<&str> = sources.iter().map(|s| s.url.as_str()).collect();
            assert_eq!(urls, ["https://a.example/x", "https://b.example/y"]);
            assert_eq!(sources[0].title, "A");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(out[n - 1], StreamEvent::Finished { .. }));
    let text = out.iter().find_map(|e| match e {
        StreamEvent::BlockStop { block, .. } => Some(block.clone()),
        _ => None,
    });
    assert_eq!(
        text,
        Some(ContentBlock::Text {
            text: "Cited.".into()
        })
    );
}
