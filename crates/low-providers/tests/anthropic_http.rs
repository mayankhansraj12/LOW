//! The Anthropic adapter against a scripted Messages API on 127.0.0.1: the beta headers a
//! request needs, and a refused beta feature (progress notes, per-message effort) asked
//! again without it, with a notice, and remembered for the model.

use futures_util::StreamExt;
use low_providers::anthropic::{Anthropic, DISPLAY_BETA, MESSAGE_EFFORT_BETA};
use low_providers::http::Secret;
use low_providers::{CancellationToken, ChatRequest, Provider};
use low_types::{Control, Message, ReasoningLevel, StreamEvent};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[derive(Clone, Debug)]
struct Seen {
    head: String,
    body: String,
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

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }

    fn betas(&self) -> Vec<String> {
        self.header("anthropic-beta")
            .map(|v| v.split(',').map(|s| s.trim().to_string()).collect())
            .unwrap_or_default()
    }
}

/// Serve `(status, content type, body)` replies in order, one per connection.
async fn serve(
    replies: Vec<(&'static str, &'static str, String)>,
) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        for (status, ty, body) in replies {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            let (head, text) = loop {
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
                        let b = String::from_utf8_lossy(&req[pos + 4..pos + 4 + len]);
                        break (head, b.into_owned());
                    }
                }
                if n == 0 {
                    break (String::from_utf8_lossy(&req).into_owned(), String::new());
                }
            };
            log.lock().unwrap().push(Seen { head, body: text });
            let out = format!(
                "HTTP/1.1 {status}\r\ncontent-type: {ty}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(out.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    (format!("http://{addr}"), seen)
}

fn ok() -> (&'static str, &'static str, String) {
    let events = [
        r#"{"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":5,"output_tokens":1}}}"#,
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":"ok"}}"#,
        r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}"#,
        r#"{"type":"message_stop"}"#,
    ];
    let body: String = events
        .iter()
        .map(|e| format!("event: x\ndata: {e}\n\n"))
        .collect();
    ("200 OK", "text/event-stream", body)
}

fn bad(message: &str) -> (&'static str, &'static str, String) {
    (
        "400 Bad Request",
        "application/json",
        format!(
            r#"{{"type":"error","error":{{"type":"invalid_request_error","message":"{message}"}}}}"#
        ),
    )
}

fn with_effort_change() -> ChatRequest {
    let mut r = ChatRequest::simple(
        "claude-opus-5-5",
        vec![
            Message::user_text("hi"),
            Message::control(Control::Effort {
                level: ReasoningLevel::Low,
            }),
        ],
    );
    r.reasoning.level = Some(ReasoningLevel::High);
    r
}

async fn notes_of(p: &Anthropic, req: ChatRequest) -> Result<Vec<String>, String> {
    let mut stream = p
        .stream(req, CancellationToken::new())
        .await
        .map_err(|e| e.to_string())?;
    let mut notes = Vec::new();
    while let Some(ev) = stream.next().await {
        if let StreamEvent::Finished { notes: n, .. } = ev.map_err(|e| e.to_string())? {
            notes = n.into_iter().map(|n| n.text).collect();
        }
    }
    Ok(notes)
}

#[tokio::test]
async fn refused_betas_fall_back_once_and_are_remembered_for_the_model() {
    let (base, seen) = serve(vec![
        bad("messages.1.output_config: Extra inputs are not permitted"),
        bad("thinking.display: Input should be 'summarized' or 'omitted'"),
        ok(),
        ok(),
        // Refused again although left out: an error, not a third retry.
        bad("thinking.display: Input should be 'summarized' or 'omitted'"),
    ])
    .await;
    let p = Anthropic::new("anthropic", Secret::new("k"), Some(&base), false);
    let notes = notes_of(&p, with_effort_change()).await.unwrap();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].contains("effort change"), "{notes:?}");
    assert!(notes[1].contains("progress notes"), "{notes:?}");
    // The next request starts without both.
    assert!(notes_of(&p, with_effort_change()).await.unwrap().is_empty());
    assert!(notes_of(&p, with_effort_change()).await.is_err());

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 5);
    let first = &seen[0];
    assert_eq!(first.betas(), [DISPLAY_BETA, MESSAGE_EFFORT_BETA]);
    assert_eq!(first.json()["thinking"]["display"], "updates");
    assert_eq!(first.json()["messages"][1]["role"], "system");
    assert_eq!(first.json()["output_config"]["effort"], "high");
    // Per-message effort refused: the change is made at the top instead.
    let second = &seen[1];
    assert_eq!(second.betas(), [DISPLAY_BETA]);
    assert_eq!(second.json()["output_config"]["effort"], "low");
    assert_eq!(second.json()["messages"].as_array().unwrap().len(), 1);
    // Progress notes refused too: summaries, no beta at all.
    for r in &seen[2..] {
        assert!(r.header("anthropic-beta").is_none(), "{}", r.head);
        assert_eq!(r.json()["thinking"]["display"], "summarized");
        assert_eq!(r.json()["output_config"]["effort"], "low");
    }
    assert_eq!(first.header("x-api-key").as_deref(), Some("k"));
}

#[tokio::test]
async fn another_400_is_an_error_without_a_retry() {
    let (base, seen) = serve(vec![bad("max_tokens: too large"), ok()]).await;
    let p = Anthropic::new("anthropic", Secret::new("k"), Some(&base), false);
    assert!(notes_of(&p, with_effort_change()).await.is_err());
    assert_eq!(seen.lock().unwrap().len(), 1);
    // Nothing was turned off.
    assert_eq!(
        p.options("claude-opus-5-5"),
        low_providers::anthropic::BodyOptions::default()
    );
}

/// Whether the answer's `Started` says its thinking blocks are progress notes.
async fn started_notes(p: &Anthropic, req: ChatRequest) -> bool {
    let mut stream = p.stream(req, CancellationToken::new()).await.unwrap();
    let mut started = None;
    while let Some(ev) = stream.next().await {
        if let StreamEvent::Started { notes, .. } = ev.unwrap() {
            started = Some(notes);
        }
    }
    started.expect("a Started event")
}

#[tokio::test]
async fn started_tells_notes_only_when_updates_were_really_sent() {
    let (base, seen) = serve(vec![
        ok(),
        bad("thinking.display: Input should be 'summarized' or 'omitted'"),
        ok(),
        ok(),
    ])
    .await;
    let p = Anthropic::new("anthropic", Secret::new("k"), Some(&base), false);
    let hi = || ChatRequest::simple("claude-opus-5-5", vec![Message::user_text("hi")]);
    assert!(started_notes(&p, hi()).await, "updates sent");
    // Refused, asked again for summaries: no notes, then or later.
    assert!(!started_notes(&p, hi()).await, "after the fallback");
    assert!(!started_notes(&p, hi()).await, "remembered");
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].json()["thinking"]["display"], "updates");
        assert_eq!(seen[3].json()["thinking"]["display"], "summarized");
    }
    // A model that writes no updates is never told to expect notes.
    let (base, _) = serve(vec![ok()]).await;
    let p = Anthropic::new("anthropic", Secret::new("k"), Some(&base), false);
    let old = ChatRequest::simple("claude-haiku-4-5", vec![Message::user_text("hi")]);
    assert!(!started_notes(&p, old).await);
}

// ---------------------------------------------------------------------------------------
// Attached files (plan-attachments 2.1, 5.4): the server decodes each file's part and finds
// the bytes that were attached.

/// Standard base64 with padding, both ways (the tests have no base64 crate).
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64(bytes: &[u8]) -> String {
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn unb64(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for c in s.bytes().filter(|c| *c != b'=') {
        let v = B64.iter().position(|x| *x == c).expect("a base64 digit") as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// A few hundred KB that do not repeat, starting as a PDF does.
fn big_pdf() -> Vec<u8> {
    let mut v = b"%PDF-1.7\n".to_vec();
    let mut x: u32 = 0x9e37_79b9;
    while v.len() < 300 * 1024 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        v.push(x as u8);
    }
    v
}

fn media(media_type: &str, bytes: &[u8], name: &str) -> low_types::ContentBlock {
    low_types::ContentBlock::Media {
        media_type: media_type.into(),
        data: b64(bytes),
        name: Some(name.into()),
        detail: None,
    }
}

fn text(t: &str) -> low_types::ContentBlock {
    low_types::ContentBlock::Text { text: t.into() }
}

#[tokio::test]
async fn the_server_reads_back_each_attached_file() {
    let pdf = big_pdf();
    let png: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3];
    let files = low_types::Message::new(
        low_types::Role::User,
        vec![
            text("[#1.f1] report.pdf (PDF, 1 page)"),
            media("application/pdf", &pdf, "report.pdf"),
            text("[#1.f2] shot.png (image, 1 × 1)"),
            media("image/png", png, "shot.png"),
            text("Compare them."),
        ],
    );
    let first = ChatRequest::simple("claude-opus-5-5", vec![files.clone()]);
    let second = ChatRequest::simple(
        "claude-opus-5-5",
        vec![
            files,
            low_types::Message::new(low_types::Role::Assistant, vec![text("They match.")]),
            Message::user_text("Sure?"),
        ],
    );
    let (base, seen) = serve(vec![ok(), ok()]).await;
    let p = Anthropic::new("anthropic", Secret::new("k"), Some(&base), false);
    assert!(notes_of(&p, first).await.unwrap().is_empty());
    assert!(notes_of(&p, second).await.unwrap().is_empty());
    let seen = seen.lock().unwrap();
    for (n, s) in seen.iter().enumerate() {
        let body = s.json();
        let parts = body["messages"][0]["content"].as_array().unwrap();
        assert_eq!(parts[1]["type"], "document");
        assert_eq!(parts[1]["title"], "report.pdf");
        assert_eq!(parts[1]["source"]["media_type"], "application/pdf");
        assert_eq!(unb64(parts[1]["source"]["data"].as_str().unwrap()), pdf);
        assert_eq!(parts[3]["type"], "image");
        assert_eq!(unb64(parts[3]["source"]["data"].as_str().unwrap()), png);
        // BP4 only once the file's message is no longer the last.
        let marked = parts[4].get("cache_control").cloned();
        match n {
            0 => assert_eq!(marked, None),
            _ => assert_eq!(
                marked,
                Some(serde_json::json!({"type": "ephemeral", "ttl": "1h"}))
            ),
        }
        // No beta is needed for files.
        assert!(
            s.betas()
                .iter()
                .all(|b| !b.contains("files") && !b.contains("pdf")),
            "{}",
            s.head
        );
    }
}

/// A web search as the Messages API streams it (the web search tool's streaming example):
/// a sentence, the `server_tool_use` start, its query in two `input_json_delta`s, its stop,
/// the `web_search_tool_result` with two results, then the answer.
fn searched() -> (&'static str, &'static str, String) {
    let events = [
        r#"{"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":5,"output_tokens":1}}}"#,
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Let me look."}}"#,
        r#"{"type":"content_block_stop","index":0}"#,
        r#"{"type":"content_block_start","index":1,"content_block":{"type":"server_tool_use","id":"srvtoolu_1","name":"web_search"}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"query\":\"rust 20"}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"27 edition\"}"}}"#,
        r#"{"type":"content_block_stop","index":1}"#,
        r#"{"type":"content_block_start","index":2,"content_block":{"type":"web_search_tool_result","tool_use_id":"srvtoolu_1","content":[{"type":"web_search_result","title":"Announcing Rust 2027","url":"https://blog.rust-lang.org/2027","encrypted_content":"enc1","page_age":"2027"},{"type":"web_search_result","title":"LWN","url":"https://lwn.net/rust","encrypted_content":"enc2"}]}}"#,
        r#"{"type":"content_block_stop","index":2}"#,
        r#"{"type":"content_block_start","index":3,"content_block":{"type":"text","text":""}}"#,
        r#"{"type":"content_block_delta","index":3,"delta":{"type":"text_delta","text":"Rust 2027 is out."}}"#,
        r#"{"type":"content_block_stop","index":3}"#,
        r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":9}}"#,
        r#"{"type":"message_stop"}"#,
    ];
    let body: String = events
        .iter()
        .map(|e| format!("event: x\ndata: {e}\n\n"))
        .collect();
    ("200 OK", "text/event-stream", body)
}

async fn events_of(p: &Anthropic, req: ChatRequest) -> Vec<StreamEvent> {
    let mut stream = p.stream(req, CancellationToken::new()).await.unwrap();
    let mut out = Vec::new();
    while let Some(ev) = stream.next().await {
        out.push(ev.unwrap());
    }
    out
}

fn search_request() -> ChatRequest {
    let mut r = ChatRequest::simple("claude-opus-5-5", vec![Message::user_text("Rust news?")]);
    r.server_tools = Arc::from([low_providers::ServerTool::WebSearch { max_uses: None }]);
    r
}

#[tokio::test]
async fn a_web_search_is_told_as_it_runs_query_first_then_results() {
    use low_types::HostedPhase;
    let (base, _) = serve(vec![searched()]).await;
    let p = Anthropic::new("anthropic", Secret::new("k"), Some(&base), false);
    let events = events_of(&p, search_request()).await;
    let hosted: Vec<(usize, HostedPhase, String, Option<usize>)> = events
        .iter()
        .enumerate()
        .filter_map(|(at, e)| match e {
            StreamEvent::HostedTool(c) => {
                assert_eq!((c.index, c.search.id.as_str()), (1, "srvtoolu_1"));
                Some((
                    at,
                    c.phase,
                    c.search.query.clone(),
                    c.search.results.as_ref().map(Vec::len),
                ))
            }
            _ => None,
        })
        .collect();
    let told: Vec<(HostedPhase, &str, Option<usize>)> = hosted
        .iter()
        .map(|(_, p, q, n)| (*p, q.as_str(), *n))
        .collect();
    // Started as the block starts, the query as it is typed, whole once the block stops,
    // then the results.
    assert_eq!(
        told,
        [
            (HostedPhase::Started, "", None),
            (HostedPhase::Started, "rust 20", None),
            (HostedPhase::Running, "rust 2027 edition", None),
            (HostedPhase::Done, "rust 2027 edition", Some(2)),
        ]
    );
    // All before the answer's text, and before any block is kept.
    let text_at = events
        .iter()
        .position(|e| matches!(e, StreamEvent::TextDelta { index: 3, .. }))
        .unwrap();
    let first_stop = events
        .iter()
        .position(|e| matches!(e, StreamEvent::BlockStop { .. }))
        .unwrap();
    assert!(
        hosted
            .iter()
            .all(|(at, ..)| *at < text_at && *at < first_stop)
    );
    // Done is the search the answer keeps.
    let message = Message::new(
        low_types::Role::Assistant,
        events
            .iter()
            .filter_map(|e| match e {
                StreamEvent::BlockStop { block, .. } => Some(block.clone()),
                _ => None,
            })
            .collect(),
    );
    let kept = low_types::search::web_searches(&message.content);
    let StreamEvent::HostedTool(done) = &events[hosted[3].0] else {
        unreachable!()
    };
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].1, done.search);
}

#[tokio::test]
async fn a_web_searchs_blocks_are_kept_byte_for_byte() {
    let (base, _) = serve(vec![searched()]).await;
    let p = Anthropic::new("anthropic", Secret::new("k"), Some(&base), false);
    let blocks: Vec<String> = events_of(&p, search_request())
        .await
        .into_iter()
        .filter_map(|e| match e {
            StreamEvent::BlockStop { block, .. } => Some(serde_json::to_string(&block).unwrap()),
            _ => None,
        })
        .collect();
    // What the adapter kept before it told searches live: the replayed blocks.
    assert_eq!(
        blocks,
        [
            r#"{"type":"text","text":"Let me look."}"#,
            r#"{"type":"opaque","origin":"anthropic","raw":"{\"id\":\"srvtoolu_1\",\"input\":{\"query\":\"rust 2027 edition\"},\"name\":\"web_search\",\"type\":\"server_tool_use\"}"}"#,
            r#"{"type":"opaque","origin":"anthropic","raw":"{\"content\":[{\"encrypted_content\":\"enc1\",\"page_age\":\"2027\",\"title\":\"Announcing Rust 2027\",\"type\":\"web_search_result\",\"url\":\"https://blog.rust-lang.org/2027\"},{\"encrypted_content\":\"enc2\",\"title\":\"LWN\",\"type\":\"web_search_result\",\"url\":\"https://lwn.net/rust\"}],\"tool_use_id\":\"srvtoolu_1\",\"type\":\"web_search_tool_result\"}"}"#,
            r#"{"type":"text","text":"Rust 2027 is out."}"#,
        ]
    );
}
