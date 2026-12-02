//! Two requests refused the same optional field at once both succeed, on each adapter
//! (plan-parallel-agents 2.4): the first records the refusal and says so; the second, whose
//! body was built before that, goes again once without the field, quietly. A scripted
//! server on 127.0.0.1 holds both refusals until both requests have arrived, so the race
//! happens every time.

use async_trait::async_trait;
use futures_util::StreamExt;
use low_providers::anthropic::{Anthropic, MESSAGE_EFFORT_BETA};
use low_providers::auth::{AuthError, TokenSource};
use low_providers::http::Secret;
use low_providers::openai_chat::{Dialect, OpenAiCompat};
use low_providers::responses::OpenAiResponses;
use low_providers::{CancellationToken, ChatRequest, Provider};
use low_types::{Control, Message, ReasoningLevel, StreamEvent};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Barrier;

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// A request as the server saw it: its head (lower-cased) and body.
#[derive(Clone, Debug)]
struct Seen {
    head: String,
    body: String,
}

/// How the server answers.
struct Script {
    /// Whether a request carries the field the server refuses.
    refuses: fn(&Seen) -> bool,
    /// The 400's JSON body.
    refusal: &'static str,
    /// A successful answer's `content-type` and SSE body.
    ok: (&'static str, String),
}

/// Serve every connection: a request with the field gets the refusal (the first two only
/// once both have arrived), any other the success. Returns the base URL and the log.
async fn serve(script: Script) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let script = Arc::new(script);
    let both = Arc::new(Barrier::new(2));
    let refused = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let (log, script, both, refused) =
                (log.clone(), script.clone(), both.clone(), refused.clone());
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = vec![0u8; 64 * 1024];
                let seen = loop {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    req.extend_from_slice(&buf[..n]);
                    if let Some(pos) = find(&req, b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&req[..pos]).to_ascii_lowercase();
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if req.len() >= pos + 4 + len {
                            let body = String::from_utf8_lossy(&req[pos + 4..pos + 4 + len]);
                            break Seen {
                                head,
                                body: body.into_owned(),
                            };
                        }
                    }
                    if n == 0 {
                        return;
                    }
                };
                let refuse = (script.refuses)(&seen);
                log.lock().unwrap().push(seen);
                let (status, ty, body) = if refuse {
                    if refused.fetch_add(1, Ordering::SeqCst) < 2 {
                        both.wait().await;
                    }
                    (
                        "400 Bad Request",
                        "application/json",
                        script.refusal.to_string(),
                    )
                } else {
                    ("200 OK", script.ok.0, script.ok.1.clone())
                };
                let out = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: {ty}\r\nconnection: close\r\n\
                     content-length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(out.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), seen)
}

/// One request to its end: the notes it finished with, or the error.
async fn notes_of(p: &dyn Provider, req: ChatRequest) -> Result<Vec<String>, String> {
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

/// Two requests at once: both succeed, and one of them gives the notice.
async fn both_succeed(p: &dyn Provider, req: ChatRequest) {
    let (a, b) = tokio::time::timeout(
        Duration::from_secs(20),
        futures_util::future::join(notes_of(p, req.clone()), notes_of(p, req)),
    )
    .await
    .expect("both ended");
    let (a, b) = (
        a.expect("the first succeeds"),
        b.expect("the second succeeds"),
    );
    assert_eq!(a.len() + b.len(), 1, "one notice: {a:?} {b:?}");
}

/// The log's requests: how many carried the field, how many did not.
fn counted(seen: &Mutex<Vec<Seen>>, refuses: fn(&Seen) -> bool) -> (usize, usize) {
    let seen = seen.lock().unwrap();
    let with = seen.iter().filter(|s| refuses(s)).count();
    (with, seen.len() - with)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn anthropic_two_requests_refused_per_message_effort_at_once_both_succeed() {
    fn refuses(s: &Seen) -> bool {
        s.head.contains(MESSAGE_EFFORT_BETA)
    }
    let events = [
        r#"{"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":5,"output_tokens":1}}}"#,
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":"ok"}}"#,
        r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}"#,
        r#"{"type":"message_stop"}"#,
    ];
    let ok = events
        .iter()
        .map(|e| format!("event: x\ndata: {e}\n\n"))
        .collect();
    let (base, seen) = serve(Script {
        refuses,
        refusal: r#"{"type":"error","error":{"type":"invalid_request_error","message":"messages.1.output_config: Extra inputs are not permitted"}}"#,
        ok: ("text/event-stream", ok),
    })
    .await;
    let p = Anthropic::new("anthropic", Secret::new("k"), Some(&base), false);
    let mut req = ChatRequest::simple(
        "claude-opus-5-5",
        vec![
            Message::user_text("hi"),
            Message::control(Control::Effort {
                level: ReasoningLevel::Low,
            }),
        ],
    );
    req.reasoning.level = Some(ReasoningLevel::High);
    both_succeed(&p, req).await;
    assert_eq!(counted(&seen, refuses), (2, 2));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn openai_chat_two_requests_refused_the_cache_key_at_once_both_succeed() {
    fn refuses(s: &Seen) -> bool {
        s.body.contains("prompt_cache_key")
    }
    let (base, seen) = serve(Script {
        refuses,
        refusal: r#"{"error":{"message":"Unknown parameter: 'prompt_cache_key'.","type":"invalid_request_error","param":"prompt_cache_key","code":"unknown_parameter"}}"#,
        ok: (
            "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n\
             data: [DONE]\n\n"
                .into(),
        ),
    })
    .await;
    let p = OpenAiCompat::new(
        "openai",
        &format!("{base}/v1"),
        Some(Secret::new("sk-test")),
        Dialect::OpenAi,
    );
    let mut req = ChatRequest::simple("gpt-6.2", vec![Message::user_text("hi")]);
    req.cache_key = Some(low_providers::cache_key("s-1"));
    both_succeed(&p, req).await;
    assert_eq!(counted(&seen, refuses), (2, 2));
}

/// Always `tok-1`.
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn responses_two_requests_refused_the_cache_key_at_once_both_succeed() {
    fn refuses(s: &Seen) -> bool {
        s.body.contains("prompt_cache_key")
    }
    let ok = "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"model\":\"gpt-6.2-sol\"}}\n\n\
event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"content_index\":0,\"delta\":\"ok\"}\n\n\
event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"ok\"}]}}\n\n\
event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":10,\"output_tokens\":1}}}\n\n";
    let (base, seen) = serve(Script {
        refuses,
        refusal: r#"{"error":{"code":"unknown_parameter","type":"invalid_request_error","message":"Unknown parameter: 'prompt_cache_key'.","param":"prompt_cache_key"}}"#,
        ok: ("text/event-stream", ok.into()),
    })
    .await;
    let p = OpenAiResponses::new("chatgpt", &format!("{base}/v1"), Arc::new(Token));
    let mut req = ChatRequest::simple("gpt-6.2-sol", vec![Message::user_text("hi")]);
    req.cache_key = Some(low_providers::cache_key("s-1"));
    both_succeed(&p, req).await;
    assert_eq!(counted(&seen, refuses), (2, 2));
}
