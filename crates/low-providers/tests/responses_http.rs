//! The Responses adapter against a scripted server on 127.0.0.1: headers, renewing the
//! token on a 401, the error answers, dropping an unsupported optional field once, a
//! cut-off stream, the model list, and web search (accepted, refused and remembered).

use async_trait::async_trait;
use futures_util::StreamExt;
use low_providers::auth::{AuthError, TokenSource};
use low_providers::http::Secret;
use low_providers::responses::OpenAiResponses;
use low_providers::{CancellationToken, ChatRequest, Provider, ProviderError, collect};
use low_types::{CHATGPT_USAGE_URL, Message, ProviderKind, StopReason, StreamEvent};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// One scripted answer.
struct Reply {
    status: &'static str,
    headers: Vec<(&'static str, String)>,
    body: String,
}

fn sse(body: &str) -> Reply {
    Reply {
        status: "200 OK",
        headers: vec![("content-type", "text/event-stream".into())],
        body: body.to_string(),
    }
}

fn json_reply(status: &'static str, body: &str) -> Reply {
    Reply {
        status,
        headers: vec![
            ("content-type", "application/json".into()),
            ("x-request-id", "req_test_1".into()),
        ],
        body: body.to_string(),
    }
}

/// A request as the server saw it.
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
}

/// Serve the replies in order, one per connection; returns the `/v1` base and the log.
async fn serve(replies: Vec<Reply>) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        for reply in replies {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            let (head, body) = loop {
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
                        let body = String::from_utf8_lossy(&req[pos + 4..pos + 4 + len]);
                        break (head, body.into_owned());
                    }
                }
                if n == 0 {
                    break (String::from_utf8_lossy(&req).into_owned(), String::new());
                }
            };
            log.lock().unwrap().push(Seen { head, body });
            let mut out = format!(
                "HTTP/1.1 {}\r\ncache-control: no-cache\r\nconnection: close\r\n",
                reply.status
            );
            for (k, v) in &reply.headers {
                out.push_str(&format!("{k}: {v}\r\n"));
            }
            out.push_str(&format!("content-length: {}\r\n\r\n", reply.body.len()));
            out.push_str(&reply.body);
            for chunk in out.as_bytes().chunks(11) {
                if sock.write_all(chunk).await.is_err() {
                    break;
                }
            }
            let _ = sock.shutdown().await;
        }
    });
    (format!("http://{addr}/v1"), seen)
}

/// Hands out `tok-1`, and `tok-2` once that is refused; counts both calls.
#[derive(Default)]
struct Tokens {
    asked: AtomicUsize,
    rejected: AtomicUsize,
    /// Refuse to renew: the refresh was terminal.
    terminal: bool,
}

#[async_trait]
impl TokenSource for Tokens {
    async fn token(&self) -> Result<Secret, AuthError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Ok(Secret::new("tok-1"))
    }

    async fn rejected(&self, rejected: &Secret) -> Result<Secret, AuthError> {
        self.rejected.fetch_add(1, Ordering::SeqCst);
        assert_eq!(rejected.expose(), "tok-1");
        if self.terminal {
            return Err(AuthError::SignInRequired(
                "Your ChatGPT sign-in has expired or was disconnected. Sign in again.".into(),
            ));
        }
        Ok(Secret::new("tok-2"))
    }
}

const OK_STREAM: &str = "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"model\":\"gpt-6.2-sol\"}}\n\n\
event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"content_index\":0,\"delta\":\"Hello, world!\"}\n\n\
event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Hello, world!\"}]}}\n\n\
event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":10,\"output_tokens\":3}}}\n\n";

fn provider(base: &str, tokens: Arc<Tokens>) -> OpenAiResponses {
    OpenAiResponses::new("chatgpt", base, tokens)
}

fn hello() -> ChatRequest {
    ChatRequest::simple(
        "gpt-6.2-sol",
        vec![Message::user_text("Say exactly: Hello, world!")],
    )
}

async fn start(p: &OpenAiResponses) -> Result<low_providers::EventStream, ProviderError> {
    p.stream(hello(), CancellationToken::new()).await
}

#[tokio::test]
async fn a_turn_sends_the_token_and_lows_own_headers() {
    let (base, seen) = serve(vec![sse(OK_STREAM)]).await;
    let tokens = Arc::new(Tokens::default());
    let p = provider(&base, tokens.clone());
    assert_eq!(p.kind(), ProviderKind::OpenAiResponses);
    let (msg, stop, usage, _) = collect(start(&p).await.unwrap()).await.unwrap();
    assert_eq!(msg.text(), "Hello, world!");
    assert_eq!(stop, StopReason::EndTurn);
    assert_eq!(usage.input, 10);

    let seen = seen.lock().unwrap();
    let r = &seen[0];
    assert!(
        r.head.starts_with("POST /v1/responses HTTP/1.1"),
        "{}",
        r.head
    );
    assert_eq!(r.header("authorization").as_deref(), Some("Bearer tok-1"));
    assert_eq!(
        r.header("content-type").as_deref(),
        Some("application/json")
    );
    assert_eq!(r.header("accept").as_deref(), Some("text/event-stream"));
    let ua = r.header("user-agent").unwrap();
    assert!(ua.starts_with("low/"), "{ua}");
    assert!(r.header("originator").is_none());
    assert!(!r.head.to_ascii_lowercase().contains("codex"));
    let body = r.json();
    assert_eq!(body["store"], false);
    assert_eq!(body["stream"], true);
    assert_eq!(body["model"], "gpt-6.2-sol");
    assert_eq!(tokens.asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_401_renews_the_token_once_and_succeeds() {
    let (base, seen) = serve(vec![
        json_reply(
            "401 Unauthorized",
            r#"{"error":{"code":"invalid_token","message":"expired"}}"#,
        ),
        sse(OK_STREAM),
    ])
    .await;
    let tokens = Arc::new(Tokens::default());
    let p = provider(&base, tokens.clone());
    let (msg, ..) = collect(start(&p).await.unwrap()).await.unwrap();
    assert_eq!(msg.text(), "Hello, world!");
    assert_eq!(tokens.rejected.load(Ordering::SeqCst), 1);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(
        seen[1].header("authorization").as_deref(),
        Some("Bearer tok-2")
    );
    assert_eq!(seen[0].body, seen[1].body, "the same request, resent");
}

#[tokio::test]
async fn a_second_401_stops_and_keeps_the_sign_in() {
    let unauthorised = r#"{"error":{"code":"subscription_sharing_invalid_user","message":"no"}}"#;
    let (base, seen) = serve(vec![
        json_reply("401 Unauthorized", unauthorised),
        json_reply("401 Unauthorized", unauthorised),
        // Never reached.
        sse(OK_STREAM),
    ])
    .await;
    let tokens = Arc::new(Tokens::default());
    let p = provider(&base, tokens.clone());
    let e = start(&p).await.err().expect("an error");
    assert!(matches!(e, ProviderError::SignIn(_)));
    let t = e.to_string();
    assert!(
        t.starts_with(
            "OpenAI could not validate this ChatGPT account for plan use. Your sign-in was kept."
        ),
        "no prefix: {t}"
    );
    assert!(t.contains("req_test_1"), "the request id is named: {t}");
    assert!(!t.contains("tok-"), "no token in the text");
    assert_eq!(
        tokens.rejected.load(Ordering::SeqCst),
        1,
        "renewed once only"
    );
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_terminal_renewal_asks_to_sign_in_again() {
    let (base, _) = serve(vec![json_reply(
        "401 Unauthorized",
        r#"{"error":{"code":"invalid_token"}}"#,
    )])
    .await;
    let tokens = Arc::new(Tokens {
        terminal: true,
        ..Default::default()
    });
    let e = start(&provider(&base, tokens)).await.err().unwrap();
    assert!(matches!(&e, ProviderError::SignIn(m) if m.contains("Sign in again")));
    assert!(!e.to_string().starts_with("authentication failed"), "{e}");
}

#[tokio::test]
async fn the_403_codes_stop_without_a_retry() {
    for code in [
        "subscription_sharing_user_not_eligible",
        "chatpass_v2_scope_not_authorized",
        "chatpass_v2_invalid_authorization_context",
        "subscription_sharing_route_not_supported",
    ] {
        let body = format!(r#"{{"error":{{"code":"{code}","message":"denied"}}}}"#);
        let (base, seen) = serve(vec![json_reply("403 Forbidden", &body), sse(OK_STREAM)]).await;
        let tokens = Arc::new(Tokens::default());
        let e = start(&provider(&base, tokens.clone())).await.err().unwrap();
        assert!(!e.retryable(), "{code}");
        assert!(e.to_string().contains(code), "{e}");
        assert_eq!(seen.lock().unwrap().len(), 1, "{code}: sent once");
        assert_eq!(tokens.rejected.load(Ordering::SeqCst), 0, "no OAuth loop");
    }
}

#[tokio::test]
async fn a_detail_403_names_the_detail() {
    let (base, _) = serve(vec![json_reply(
        "403 Forbidden",
        r#"{"detail":"Country, region, or territory not supported"}"#,
    )])
    .await;
    let e = start(&provider(&base, Arc::new(Tokens::default())))
        .await
        .err()
        .unwrap();
    assert!(e.to_string().starts_with(
        "OpenAI refused this request (403): Country, region, or territory not supported. This can be a policy or region restriction."
    ));
}

#[tokio::test]
async fn the_usage_limit_is_not_retryable_and_a_plain_429_is() {
    let (base, _) = serve(vec![json_reply(
        "429 Too Many Requests",
        r#"{"error":{"code":"subscription_sharing_usage_limit_exceeded","message":"limit"}}"#,
    )])
    .await;
    let e = start(&provider(&base, Arc::new(Tokens::default())))
        .await
        .err()
        .unwrap();
    assert!(!e.retryable());
    assert!(e.to_string().contains(CHATGPT_USAGE_URL));
    assert!(e.to_string().starts_with("Usage limit reached."));

    let mut plain = json_reply(
        "429 Too Many Requests",
        r#"{"error":{"code":"rate_limit_exceeded","message":"slow down"}}"#,
    );
    plain.headers.push(("retry-after", "3".into()));
    let (base, _) = serve(vec![plain]).await;
    let e = start(&provider(&base, Arc::new(Tokens::default())))
        .await
        .err()
        .unwrap();
    assert!(e.retryable());
    assert_eq!(e.retry_after_secs(), Some(3));
}

#[tokio::test]
async fn a_503_is_retryable_and_keeps_the_sign_in() {
    let (base, _) = serve(vec![json_reply(
        "503 Service Unavailable",
        r#"{"error":{"code":"subscription_sharing_user_unavailable","message":"later"}}"#,
    )])
    .await;
    let tokens = Arc::new(Tokens::default());
    let e = start(&provider(&base, tokens.clone())).await.err().unwrap();
    assert!(matches!(e, ProviderError::Http { status: 503, .. }));
    assert!(e.retryable());
    assert!(e.to_string().contains("Your sign-in was kept."));
    assert_eq!(tokens.rejected.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn an_unsupported_include_is_dropped_once_with_a_note() {
    let unsupported = r#"{"error":{"code":"subscription_sharing_unsupported_capability","message":"include is not supported","param":"include"}}"#;
    let (base, seen) = serve(vec![
        json_reply("400 Bad Request", unsupported),
        sse(OK_STREAM),
        // The next turn leaves it out from the start.
        sse(OK_STREAM),
        // Refused again although left out: not resent a second time.
        json_reply("400 Bad Request", unsupported),
    ])
    .await;
    let p = provider(&base, Arc::new(Tokens::default()));
    let mut stream = start(&p).await.unwrap();
    let mut notes = Vec::new();
    while let Some(ev) = stream.next().await {
        if let StreamEvent::Finished { notes: n, .. } = ev.unwrap() {
            notes = n;
        }
    }
    assert_eq!(notes.len(), 1);
    assert!(notes[0].text.contains("`include`"), "{:?}", notes[0]);
    let _ = collect(start(&p).await.unwrap()).await.unwrap();
    let e = start(&p).await.err().unwrap();
    assert!(
        e.to_string()
            .starts_with("The ChatGPT plan route does not support `include`.")
    );

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    assert!(seen[0].json().get("include").is_some());
    for r in &seen[1..] {
        assert!(r.json().get("include").is_none(), "{}", r.body);
        assert_eq!(
            r.json()["reasoning"]["summary"],
            "auto",
            "only `include` was dropped"
        );
    }
}

#[tokio::test]
async fn an_unsupported_model_is_not_resent() {
    let (base, seen) = serve(vec![
        json_reply(
            "400 Bad Request",
            r#"{"error":{"code":"subscription_sharing_unsupported_capability","message":"model","param":"model"}}"#,
        ),
        sse(OK_STREAM),
    ])
    .await;
    let e = start(&provider(&base, Arc::new(Tokens::default())))
        .await
        .err()
        .unwrap();
    assert!(e.to_string().contains("pick another"));
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_stream_without_completion_is_an_error() {
    let cut = "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{}}\n\n\
event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"Hal\"}\n\n";
    let (base, _) = serve(vec![sse(cut)]).await;
    let stream = start(&provider(&base, Arc::new(Tokens::default())))
        .await
        .unwrap();
    let e = collect(stream).await.unwrap_err();
    assert_eq!(
        e.to_string(),
        "The response was cut off before it completed."
    );
}

#[tokio::test]
async fn a_failed_stream_is_the_limit_notice_with_the_request_id() {
    let failed = "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{}}\n\n\
event: response.failed\ndata: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"subscription_sharing_usage_limit_exceeded\",\"message\":\"limit\"}}}\n\n";
    let mut reply = sse(failed);
    reply
        .headers
        .push(("openai-request-id", "req_stream_7".into()));
    let (base, _) = serve(vec![reply]).await;
    let stream = start(&provider(&base, Arc::new(Tokens::default())))
        .await
        .unwrap();
    let e = collect(stream).await.unwrap_err();
    let t = e.to_string();
    assert!(t.starts_with("Usage limit reached."), "{t}");
    assert!(t.contains("req_stream_7"), "{t}");
}

#[tokio::test]
async fn models_are_listed_with_the_token_and_renewed_on_401() {
    let catalog = r#"{"models":[
        {"slug":"gpt-6.2-sol","display_name":"GPT-6.2 Sol","visibility":"list"},
        {"slug":"gpt-internal","display_name":"Internal","visibility":"hide"},
        {"slug":"gpt-6.1-sol","display_name":"GPT-6.1 Sol","visibility":"list"}]}"#;
    let (base, seen) = serve(vec![
        json_reply("401 Unauthorized", r#"{"error":{"code":"invalid_token"}}"#),
        json_reply("200 OK", catalog),
    ])
    .await;
    let tokens = Arc::new(Tokens::default());
    let models = provider(&base, tokens.clone()).list_models().await.unwrap();
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["gpt-6.2-sol", "gpt-6.1-sol"]);
    assert_eq!(models[0].name, "GPT-6.2 Sol");
    let seen = seen.lock().unwrap();
    assert!(seen[1].head.starts_with("GET /v1/models HTTP/1.1"));
    assert_eq!(
        seen[1].header("authorization").as_deref(),
        Some("Bearer tok-2")
    );
    assert_eq!(tokens.rejected.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_sign_in_error_stops_before_any_request() {
    struct NoSignIn;
    #[async_trait]
    impl TokenSource for NoSignIn {
        async fn token(&self) -> Result<Secret, AuthError> {
            Err(AuthError::SignInRequired(
                "Not signed in to ChatGPT. Run `low auth login chatgpt`.".into(),
            ))
        }
        async fn rejected(&self, _: &Secret) -> Result<Secret, AuthError> {
            unreachable!()
        }
    }
    let p = OpenAiResponses::new("chatgpt", "http://127.0.0.1:9/v1", Arc::new(NoSignIn));
    let e = start(&p).await.err().unwrap();
    assert!(matches!(e, ProviderError::SignIn(m) if m.contains("low auth login chatgpt")));
    assert!(p.list_models().await.is_err());
}

fn keyed(session: &str) -> ChatRequest {
    let mut r = hello();
    r.cache_key = Some(low_providers::cache_key(session));
    r
}

const CACHED_STREAM: &str = "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":1200,\"input_tokens_details\":{\"cached_tokens\":1024},\"output_tokens\":3}}}\n\n";

#[tokio::test]
async fn the_cache_key_is_sent_on_every_turn_of_a_session() {
    let (base, seen) = serve(vec![sse(CACHED_STREAM), sse(OK_STREAM), sse(OK_STREAM)]).await;
    let p = provider(&base, Arc::new(Tokens::default()));
    let c = CancellationToken::new();
    let (_, _, usage, _) = collect(p.stream(keyed("s-1"), c.clone()).await.unwrap())
        .await
        .unwrap();
    assert_eq!(usage.cache_read, 1024, "cached tokens are read");
    assert_eq!(usage.input, 176);
    let _ = collect(p.stream(keyed("s-1"), c.clone()).await.unwrap()).await;
    let _ = collect(p.stream(keyed("s-2"), c).await.unwrap()).await;
    let seen = seen.lock().unwrap();
    let key = |i: usize| {
        seen[i].json()["prompt_cache_key"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(key(0), key(1), "stable within a session");
    assert_ne!(key(0), key(2), "different across sessions");
    assert_eq!(
        seen[0].body, seen[1].body,
        "the same request, the same bytes"
    );
    for r in seen.iter() {
        assert_eq!(r.json()["store"], false);
        assert!(r.json().get("prompt_cache_retention").is_none());
    }
}

#[tokio::test]
async fn a_refused_cache_key_is_dropped_once_with_a_note() {
    for refusal in [
        r#"{"error":{"code":"subscription_sharing_unsupported_capability","message":"prompt_cache_key is not supported","param":"prompt_cache_key"}}"#,
        r#"{"error":{"code":"unknown_parameter","type":"invalid_request_error","message":"Unknown parameter: 'prompt_cache_key'.","param":"prompt_cache_key"}}"#,
        r#"{"error":{"code":null,"type":"invalid_request_error","message":"Unrecognized request argument supplied: prompt_cache_key","param":null}}"#,
    ] {
        let (base, seen) = serve(vec![
            json_reply("400 Bad Request", refusal),
            sse(OK_STREAM),
            sse(OK_STREAM),
            // Refused again although left out: not resent a second time.
            json_reply("400 Bad Request", refusal),
        ])
        .await;
        let p = provider(&base, Arc::new(Tokens::default()));
        let c = CancellationToken::new();
        let mut stream = p.stream(keyed("s-1"), c.clone()).await.unwrap();
        let mut notes = Vec::new();
        while let Some(ev) = stream.next().await {
            if let StreamEvent::Finished { notes: n, .. } = ev.unwrap() {
                notes = n;
            }
        }
        assert_eq!(notes.len(), 1, "{refusal}");
        assert!(
            notes[0].text.contains("`prompt_cache_key`"),
            "{:?}",
            notes[0]
        );
        let _ = collect(p.stream(keyed("s-1"), c.clone()).await.unwrap()).await;
        assert!(p.stream(keyed("s-1"), c).await.is_err());

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 4, "{refusal}");
        assert!(seen[0].json().get("prompt_cache_key").is_some());
        for r in &seen[1..] {
            assert!(r.json().get("prompt_cache_key").is_none(), "{}", r.body);
            assert!(
                r.json().get("include").is_some(),
                "only the key was dropped"
            );
        }
    }
}

/// A turn of `hello` with a tool call answered and an effort change after it.
fn with_tool_and_effort() -> ChatRequest {
    use low_types::{ContentBlock, Control, ReasoningLevel, ResultPart, Role};
    let mut r = hello();
    r.messages = Arc::from(vec![
        Message::user_text("Read a.rs"),
        Message::new(
            Role::Assistant,
            vec![ContentBlock::ToolUse {
                id: "call_1".into(),
                name: "read".into(),
                input: serde_json::json!({"path": "a.rs"}),
                raw: None,
            }],
        ),
        Message::new(
            Role::User,
            vec![ContentBlock::ToolResult {
                tool_use_id: "call_1".into(),
                content: vec![ResultPart::text("fn main() {}")],
                is_error: false,
            }],
        ),
        Message::control(Control::Effort {
            level: ReasoningLevel::Low,
        }),
    ]);
    r.reasoning.level = Some(ReasoningLevel::Medium);
    r
}

/// Run one request to its end and return the notes it finished with.
async fn notes_of(p: &OpenAiResponses, req: ChatRequest) -> Vec<String> {
    let mut stream = p.stream(req, CancellationToken::new()).await.unwrap();
    let mut notes = Vec::new();
    while let Some(ev) = stream.next().await {
        if let StreamEvent::Finished { notes: n, .. } = ev.unwrap() {
            notes = n.into_iter().map(|n| n.text).collect();
        }
    }
    notes
}

#[tokio::test]
async fn refused_cache_options_breakpoints_and_updates_are_each_dropped_once() {
    let refuse = |param: &str| {
        json_reply(
            "400 Bad Request",
            &format!(
                r#"{{"error":{{"code":"subscription_sharing_unsupported_capability","message":"not supported","param":"{param}"}}}}"#
            ),
        )
    };
    let (base, seen) = serve(vec![
        // The breakpoint on the tool output (the third item, in its array form).
        refuse("input[2].output[0].prompt_cache_breakpoint"),
        // The effort change, named by its item.
        refuse("input[3].type"),
        // The options themselves.
        refuse("prompt_cache_options.ttl"),
        sse(OK_STREAM),
        sse(OK_STREAM),
    ])
    .await;
    let p = provider(&base, Arc::new(Tokens::default()));
    let notes = notes_of(&p, with_tool_and_effort()).await;
    assert_eq!(notes.len(), 3, "{notes:?}");
    assert!(notes[0].contains("`prompt_cache_breakpoint`"), "{notes:?}");
    assert!(notes[1].contains("`configuration_update`"), "{notes:?}");
    assert!(notes[1].contains("re-reads"), "{notes:?}");
    assert!(notes[2].contains("`prompt_cache_options`"), "{notes:?}");
    // The next request starts without all three, with no notice.
    assert!(notes_of(&p, with_tool_and_effort()).await.is_empty());

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 5);
    let b0 = seen[0].json();
    assert_eq!(b0["prompt_cache_options"]["mode"], "explicit");
    assert!(b0["input"][2]["output"][0]["prompt_cache_breakpoint"].is_object());
    assert_eq!(b0["input"][3]["type"], "configuration_update");
    assert_eq!(b0["reasoning"]["effort"], "medium");
    // Breakpoints gone: implicit mode, the plain string forms.
    let b1 = seen[1].json();
    assert_eq!(b1["prompt_cache_options"]["mode"], "implicit");
    assert!(!seen[1].body.contains("prompt_cache_breakpoint"));
    assert_eq!(b1["input"][2]["output"], "fn main() {}");
    assert_eq!(b1["input"][3]["type"], "configuration_update");
    // The update gone: the change replaces the top-level effort.
    let b2 = seen[2].json();
    assert!(!seen[2].body.contains("configuration_update"));
    assert_eq!(b2["reasoning"]["effort"], "low");
    for r in &seen[3..] {
        let b = r.json();
        assert!(b.get("prompt_cache_options").is_none(), "{}", r.body);
        assert!(!r.body.contains("prompt_cache_breakpoint"));
        assert!(!r.body.contains("configuration_update"));
        assert!(b.get("include").is_some(), "only the three were dropped");
        assert_eq!(b["reasoning"]["effort"], "low");
    }
}

#[tokio::test]
async fn an_invalid_parameter_refusal_of_cache_options_is_dropped_once() {
    // What gpt-6-luna on the ChatGPT plan answered: `invalid_parameter`, with the field in
    // `param` (and, in the second form, only in the message).
    for refusal in [
        r#"{"error":{"code":"invalid_parameter","type":"invalid_request_error","message":"prompt_cache_options is not supported on this model","param":"prompt_cache_options"}}"#,
        r#"{"error":{"code":"invalid_parameter","type":"invalid_request_error","message":"prompt_cache_options is not supported on this model","param":null}}"#,
    ] {
        let (base, seen) = serve(vec![
            json_reply("400 Bad Request", refusal),
            sse(OK_STREAM),
            sse(OK_STREAM),
        ])
        .await;
        let p = provider(&base, Arc::new(Tokens::default()));
        let notes = notes_of(&p, with_tool_and_effort()).await;
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("`prompt_cache_options`"), "{notes:?}");
        assert!(notes_of(&p, with_tool_and_effort()).await.is_empty());
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        for r in &seen[1..] {
            assert!(r.json().get("prompt_cache_options").is_none(), "{}", r.body);
            assert!(!r.body.contains("prompt_cache_breakpoint"));
        }
    }
}

#[tokio::test]
async fn a_capability_refusal_naming_only_input_drops_the_update() {
    // What the plan route answered for an effort change: the whole `input` named.
    let (base, seen) = serve(vec![
        json_reply(
            "400 Bad Request",
            r#"{"error":{"code":"subscription_sharing_unsupported_capability","message":"The ChatGPT plan route does not support `input`.","param":"input"}}"#,
        ),
        sse(OK_STREAM),
    ])
    .await;
    let p = provider(&base, Arc::new(Tokens::default()));
    let notes = notes_of(&p, with_tool_and_effort()).await;
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("`configuration_update`"), "{notes:?}");
    let seen = seen.lock().unwrap();
    assert!(seen[0].body.contains("configuration_update"));
    assert!(!seen[1].body.contains("configuration_update"));
    assert_eq!(seen[1].json()["reasoning"]["effort"], "low");
}

#[tokio::test]
async fn the_plan_route_never_sends_cache_options_breakpoints_or_updates() {
    let (base, seen) = serve(vec![sse(OK_STREAM)]).await;
    let p = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()));
    assert!(notes_of(&p, with_tool_and_effort()).await.is_empty());
    let seen = seen.lock().unwrap();
    let body = &seen[0].body;
    assert!(!body.contains("prompt_cache_options"), "{body}");
    assert!(!body.contains("prompt_cache_breakpoint"), "{body}");
    assert!(!body.contains("configuration_update"), "{body}");
    let b = seen[0].json();
    assert_eq!(
        b["reasoning"]["effort"], "low",
        "the change replaces the top level"
    );
}

#[tokio::test]
async fn a_session_s_requests_carry_its_key_as_session_headers() {
    let (base, seen) = serve(vec![sse(OK_STREAM), sse(OK_STREAM), sse(OK_STREAM)]).await;
    let p = provider(&base, Arc::new(Tokens::default()));
    let mut keyed = hello();
    keyed.cache_key = Some("low-0123456789abcdef".into());
    notes_of(&p, keyed.clone()).await;
    notes_of(&p, keyed).await;
    // Without a key: no session headers at all.
    notes_of(&p, hello()).await;
    let seen = seen.lock().unwrap();
    for r in &seen[..2] {
        for h in ["session-id", "thread-id", "x-client-request-id"] {
            assert_eq!(
                r.header(h).as_deref(),
                Some("low-0123456789abcdef"),
                "{h}: {}",
                r.head
            );
        }
        assert!(r.header("originator").is_none());
        assert!(!r.head.to_ascii_lowercase().contains("codex"));
    }
    assert!(seen[2].header("session-id").is_none());
}

#[tokio::test]
async fn a_refusal_named_only_in_the_message_is_recognised() {
    let (base, seen) = serve(vec![
        json_reply(
            "400 Bad Request",
            r#"{"error":{"code":null,"type":"invalid_request_error","message":"Unknown parameter: 'prompt_cache_options'.","param":null}}"#,
        ),
        sse(OK_STREAM),
    ])
    .await;
    let p = provider(&base, Arc::new(Tokens::default()));
    let notes = notes_of(&p, hello()).await;
    assert_eq!(notes.len(), 1);
    assert!(
        seen.lock().unwrap()[1]
            .json()
            .get("prompt_cache_options")
            .is_none()
    );
}

#[tokio::test]
async fn an_absent_cache_write_count_reads_as_zero() {
    // The plan route leaves `cache_write_tokens` out (the raw object is logged at debug
    // level to tell that from a 0); the usage still adds up.
    let (base, _) = serve(vec![sse(CACHED_STREAM)]).await;
    let p = provider(&base, Arc::new(Tokens::default()));
    let (_, _, usage, _) = collect(start(&p).await.unwrap()).await.unwrap();
    assert_eq!(
        (usage.cache_read, usage.cache_write, usage.input),
        (1024, 0, 176)
    );
}

// ---------------------------------------------------------------------------------------
// Web search on the plan route: accepted, refused (dropped and sent again once, with a
// note), and remembered by provider id and model across provider values.

/// Refusals kept in memory, as `refusals.toml` keeps them across processes.
#[derive(Default)]
struct Remembered(Mutex<Vec<(String, String, String)>>);

impl low_providers::Refusals for Remembered {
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
        let mut v = self.0.lock().unwrap();
        let entry = (provider.to_string(), model.to_string(), field.to_string());
        if !v.contains(&entry) {
            v.push(entry);
        }
    }
}

fn searching(model: &str) -> ChatRequest {
    let mut r = ChatRequest::simple(model, vec![Message::user_text("What is new in Rust?")]);
    r.server_tools = Arc::from([low_providers::ServerTool::WebSearch { max_uses: None }]);
    r
}

fn has_search(s: &Seen) -> bool {
    s.json()["tools"]
        .as_array()
        .is_some_and(|t| t.iter().any(|t| t["type"] == "web_search"))
}

/// A search, then an answer that cites two pages (one twice).
const SEARCH_STREAM: &str = "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"model\":\"gpt-6.2-sol\"}}\n\n\
event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"web_search_call\",\"id\":\"ws_1\",\"status\":\"completed\",\"action\":{\"type\":\"search\",\"query\":\"rust news\"}}}\n\n\
event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":1,\"content_index\":0,\"delta\":\"Rust 2027 is out.\"}\n\n\
event: response.output_text.annotation.added\ndata: {\"type\":\"response.output_text.annotation.added\",\"output_index\":1,\"content_index\":0,\"annotation_index\":0,\"annotation\":{\"type\":\"url_citation\",\"url\":\"https://blog.rust-lang.org/2027\",\"title\":\"Rust 2027\",\"start_index\":0,\"end_index\":16}}\n\n\
event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"output_index\":1,\"item\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Rust 2027 is out.\",\"annotations\":[{\"type\":\"url_citation\",\"url\":\"https://blog.rust-lang.org/2027\",\"title\":\"Rust 2027\"},{\"type\":\"url_citation\",\"url\":\"https://lwn.net/rust\",\"title\":\"LWN\"}]}]}}\n\n\
event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":10,\"output_tokens\":3}}}\n\n";

const HOSTED_REFUSED: &str = r#"{"error":{"code":"subscription_sharing_unsupported_capability","message":"Hosted tools are not supported for this model.","param":"tools"}}"#;

/// Run one request to its end: its events.
async fn events_of(p: &OpenAiResponses, req: ChatRequest) -> Vec<StreamEvent> {
    let mut stream = p.stream(req, CancellationToken::new()).await.unwrap();
    let mut out = Vec::new();
    while let Some(ev) = stream.next().await {
        out.push(ev.unwrap());
    }
    out
}

#[tokio::test]
async fn an_accepted_search_is_sent_kept_and_its_citations_told() {
    let (base, seen) = serve(vec![sse(SEARCH_STREAM)]).await;
    let p = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()));
    let events = events_of(&p, searching("gpt-6.2-sol")).await;
    let seen = seen.lock().unwrap();
    assert!(has_search(&seen[0]), "{}", seen[0].body);
    let kept = events.iter().any(|e| {
        matches!(e, StreamEvent::BlockStop { block: low_types::ContentBlock::Opaque { raw, .. }, .. }
            if raw.contains("web_search_call"))
    });
    assert!(kept, "the call is kept to replay");
    let sources = events.iter().find_map(|e| match e {
        StreamEvent::Sources { sources } => Some(sources.clone()),
        _ => None,
    });
    let sources = sources.expect("the citations are told");
    let urls: Vec<&str> = sources.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(
        urls,
        ["https://blog.rust-lang.org/2027", "https://lwn.net/rust"]
    );
    assert_eq!(sources[0].title, "Rust 2027");
    // Told before the end, with no note.
    assert!(matches!(events.last(), Some(StreamEvent::Finished { notes, .. }) if notes.is_empty()));
}

#[tokio::test]
async fn a_refused_search_is_dropped_sent_again_once_and_remembered() {
    let store = Arc::new(Remembered::default());
    let (base, seen) = serve(vec![
        json_reply("400 Bad Request", HOSTED_REFUSED),
        sse(OK_STREAM),
        // The model's next turn leaves it out from the start.
        sse(OK_STREAM),
        // Another model still asks for it.
        sse(OK_STREAM),
    ])
    .await;
    let p = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()))
        .with_refusals(store.clone());
    let notes = notes_of(&p, searching("gpt-6-luna")).await;
    assert_eq!(
        notes,
        ["ChatGPT plan: web search is not available for this model."]
    );
    assert!(p.search_refused("gpt-6-luna"));
    assert!(notes_of(&p, searching("gpt-6-luna")).await.is_empty());
    assert!(notes_of(&p, searching("gpt-6.2-sol")).await.is_empty());
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    assert!(has_search(&seen[0]));
    assert!(!has_search(&seen[1]), "sent again without it");
    // The same request otherwise: only the hosted tool went.
    let (mut a, b) = (seen[0].json(), seen[1].json());
    a["tools"]
        .as_array_mut()
        .unwrap()
        .retain(|t| t["type"] != "web_search");
    if a["tools"].as_array().unwrap().is_empty() {
        a.as_object_mut().unwrap().remove("tools");
    }
    assert_eq!(a, b);
    assert!(!has_search(&seen[2]));
    assert!(has_search(&seen[3]), "another model is asked as before");
    assert_eq!(
        low_providers::Refusals::load(&*store, "chatgpt", "gpt-6-luna"),
        [low_providers::responses::FIELD_WEB_SEARCH]
    );
}

#[tokio::test]
async fn a_remembered_refusal_leaves_search_out_from_the_first_request() {
    let store = Arc::new(Remembered::default());
    low_providers::Refusals::remember(
        &*store,
        "chatgpt",
        "gpt-6-luna",
        low_providers::responses::FIELD_WEB_SEARCH,
    );
    let (base, seen) = serve(vec![sse(OK_STREAM), sse(OK_STREAM)]).await;
    // A new provider value over the same store, as a later process has.
    let p = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()))
        .with_refusals(store.clone());
    assert!(notes_of(&p, searching("gpt-6-luna")).await.is_empty());
    // Another slot of the plan keeps its own.
    let other = OpenAiResponses::plan_route("chatgpt-work", &base, Arc::new(Tokens::default()))
        .with_refusals(store);
    assert!(notes_of(&other, searching("gpt-6-luna")).await.is_empty());
    let seen = seen.lock().unwrap();
    assert!(!has_search(&seen[0]));
    assert!(has_search(&seen[1]));
}

#[tokio::test]
async fn a_400_about_lows_own_tools_or_without_search_is_not_a_search_refusal() {
    let own = r#"{"error":{"code":"invalid_request_error","message":"bad schema","param":"tools[0].tools[1].parameters"}}"#;
    let (base, seen) = serve(vec![
        json_reply("400 Bad Request", own),
        json_reply("400 Bad Request", HOSTED_REFUSED),
    ])
    .await;
    let p = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()));
    let mut req = searching("gpt-6-luna");
    req.tools = Arc::from([low_types::ToolSpec {
        name: "read".into(),
        description: "Read a file.".into(),
        input_schema: serde_json::json!({"type": "object"}),
    }]);
    assert!(p.stream(req, CancellationToken::new()).await.is_err());
    assert!(!p.search_refused("gpt-6-luna"));
    // A body without the tool is never refused for it.
    assert!(p.stream(hello(), CancellationToken::new()).await.is_err());
    assert_eq!(seen.lock().unwrap().len(), 2);
    assert!(!p.search_refused("gpt-6.2-sol"));
}

// ---------------------------------------------------------------------------------------
// Attached files on the plan route (plan-attachments 2.2, 5.8): the server reads back each
// file, a refused `detail` on a file is dropped and sent again once, and a refused
// `input_file` is remembered so the route's limits say `pdf: false` from then on.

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

const SMALL_PDF: &[u8] = b"%PDF-1.7\n%%EOF\n";
const SMALL_PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 7, 7];

/// A message with a PDF and an image, the PDF at `detail: low` and the image at `high`.
fn with_files(model: &str) -> ChatRequest {
    use low_types::{ContentBlock, MediaDetail, Role};
    let media = |mt: &str, bytes: &[u8], name: &str, d| ContentBlock::Media {
        media_type: mt.into(),
        data: b64(bytes),
        name: Some(name.into()),
        detail: Some(d),
    };
    let text = |t: &str| ContentBlock::Text { text: t.into() };
    ChatRequest::simple(
        model,
        vec![Message::new(
            Role::User,
            vec![
                text("[#1.f1] a.pdf (PDF, 1 page)"),
                media("application/pdf", SMALL_PDF, "a.pdf", MediaDetail::Low),
                text("[#1.f2] b.png (image, 1 × 1)"),
                media("image/png", SMALL_PNG, "b.png", MediaDetail::High),
                text("What are these?"),
            ],
        )],
    )
}

/// The bytes of a `data:` URL.
fn bytes_of(url: &str) -> Vec<u8> {
    unb64(url.split_once(";base64,").unwrap().1)
}

#[tokio::test]
async fn the_plan_route_reads_back_each_attached_file() {
    let (base, seen) = serve(vec![sse(OK_STREAM)]).await;
    let p = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()));
    assert!(notes_of(&p, with_files("gpt-6.2-sol")).await.is_empty());
    let seen = seen.lock().unwrap();
    let parts = seen[0].json()["input"][0]["content"].clone();
    assert_eq!(parts[1]["type"], "input_file");
    assert_eq!(parts[1]["filename"], "a.pdf");
    assert_eq!(parts[1]["detail"], "low");
    assert_eq!(bytes_of(parts[1]["file_data"].as_str().unwrap()), SMALL_PDF);
    assert_eq!(parts[3]["type"], "input_image");
    assert_eq!(parts[3]["detail"], "high");
    assert_eq!(bytes_of(parts[3]["image_url"].as_str().unwrap()), SMALL_PNG);
}

#[tokio::test]
async fn a_refused_file_detail_is_dropped_sent_again_once_and_remembered() {
    let store = Arc::new(Remembered::default());
    let refused = r#"{"error":{"code":"invalid_parameter","message":"Unknown parameter: 'input[0].content[1].detail'.","param":"input[0].content[1].detail"}}"#;
    let (base, seen) = serve(vec![
        json_reply("400 Bad Request", refused),
        sse(OK_STREAM),
        sse(OK_STREAM),
    ])
    .await;
    let p = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()))
        .with_refusals(store.clone());
    let notes = notes_of(&p, with_files("gpt-6-luna")).await;
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("`detail` on a PDF"), "{notes:?}");
    let l = low_providers::Provider::input_limits(&p, "gpt-6-luna", None);
    assert!(l.pdf && !l.pdf_detail);
    // A new provider value over the same store knows it from the first request.
    let again = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()))
        .with_refusals(store.clone());
    assert!(notes_of(&again, with_files("gpt-6-luna")).await.is_empty());
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].json()["input"][0]["content"][1]["detail"], "low");
    for s in &seen[1..] {
        let parts = s.json()["input"][0]["content"].clone();
        assert!(parts[1].get("detail").is_none(), "{}", s.body);
        assert_eq!(parts[3]["detail"], "high", "images keep theirs");
    }
    assert_eq!(
        low_providers::Refusals::load(&*store, "chatgpt", "gpt-6-luna"),
        [low_providers::responses::FIELD_FILE_DETAIL]
    );
}

#[tokio::test]
async fn a_refused_input_file_is_remembered_and_the_limits_say_text() {
    let store = Arc::new(Remembered::default());
    let refused = r#"{"error":{"code":"subscription_sharing_unsupported_capability","message":"File inputs are not supported for this model.","param":"input"}}"#;
    let (base, seen) = serve(vec![json_reply("400 Bad Request", refused)]).await;
    let p = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()))
        .with_refusals(store.clone());
    let before = low_providers::Provider::input_limits(&p, "gpt-6-luna", None);
    assert!(before.pdf);
    let e = p
        .stream(with_files("gpt-6-luna"), CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert!(!e.retryable());
    assert!(
        e.to_string()
            .contains(low_providers::responses::INPUT_FILE_REFUSED),
        "{e}"
    );
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "the adapter cannot send text itself"
    );
    // The engine, asking again, sends the PDF's text; images still go.
    let after = low_providers::Provider::input_limits(&p, "gpt-6-luna", None);
    assert!(!after.pdf && after.vision);
    assert!(low_providers::Provider::input_limits(&p, "gpt-6.2-sol", None).pdf);
    assert_eq!(
        low_providers::Refusals::load(&*store, "chatgpt", "gpt-6-luna"),
        [low_providers::responses::FIELD_INPUT_FILE]
    );
    // Remembered across provider values.
    let again = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()))
        .with_refusals(store);
    assert!(!low_providers::Provider::input_limits(&again, "gpt-6-luna", None).pdf);
}

#[tokio::test]
async fn a_refusal_of_something_else_is_not_a_file_refusal() {
    // An image part named, or a 400 that names no file: not remembered as a file refusal.
    let image = r#"{"error":{"code":"invalid_parameter","message":"Invalid image.","param":"input[0].content[3]"}}"#;
    let other = r#"{"error":{"code":"invalid_value","message":"Something else.","param":""}}"#;
    let store = Arc::new(Remembered::default());
    let (base, _) = serve(vec![
        json_reply("400 Bad Request", image),
        json_reply("400 Bad Request", other),
    ])
    .await;
    let p = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()))
        .with_refusals(store.clone());
    for _ in 0..2 {
        assert!(
            p.stream(with_files("gpt-6-luna"), CancellationToken::new())
                .await
                .is_err()
        );
    }
    let l = low_providers::Provider::input_limits(&p, "gpt-6-luna", None);
    assert!(l.pdf && l.pdf_detail);
    assert!(low_providers::Refusals::load(&*store, "chatgpt", "gpt-6-luna").is_empty());
}

/// Two built-in web calls as the route streams them (the Responses streaming events): each
/// `web_search_call` item is added without its action, then `in_progress`, `searching` and
/// `completed` with only its id, then the item done with its action. Then the answer.
const LIVE_SEARCH_STREAM: &str = "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"model\":\"gpt-6.2-sol\"}}\n\n\
event: response.output_item.added\ndata: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"web_search_call\",\"id\":\"ws_1\",\"status\":\"in_progress\"},\"sequence_number\":1}\n\n\
event: response.web_search_call.in_progress\ndata: {\"type\":\"response.web_search_call.in_progress\",\"output_index\":0,\"item_id\":\"ws_1\",\"sequence_number\":2}\n\n\
event: response.web_search_call.searching\ndata: {\"type\":\"response.web_search_call.searching\",\"output_index\":0,\"item_id\":\"ws_1\",\"sequence_number\":3}\n\n\
event: response.web_search_call.completed\ndata: {\"type\":\"response.web_search_call.completed\",\"output_index\":0,\"item_id\":\"ws_1\",\"sequence_number\":4}\n\n\
event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"web_search_call\",\"id\":\"ws_1\",\"status\":\"completed\",\"action\":{\"type\":\"search\",\"query\":\"rust news\"}},\"sequence_number\":5}\n\n\
event: response.output_item.added\ndata: {\"type\":\"response.output_item.added\",\"output_index\":1,\"item\":{\"type\":\"web_search_call\",\"id\":\"ws_2\",\"status\":\"in_progress\"},\"sequence_number\":6}\n\n\
event: response.web_search_call.in_progress\ndata: {\"type\":\"response.web_search_call.in_progress\",\"output_index\":1,\"item_id\":\"ws_2\",\"sequence_number\":7}\n\n\
event: response.web_search_call.searching\ndata: {\"type\":\"response.web_search_call.searching\",\"output_index\":1,\"item_id\":\"ws_2\",\"sequence_number\":8}\n\n\
event: response.web_search_call.completed\ndata: {\"type\":\"response.web_search_call.completed\",\"output_index\":1,\"item_id\":\"ws_2\",\"sequence_number\":9}\n\n\
event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"output_index\":1,\"item\":{\"type\":\"web_search_call\",\"id\":\"ws_2\",\"status\":\"completed\",\"action\":{\"type\":\"open_page\",\"url\":\"https://blog.rust-lang.org/2027\"}},\"sequence_number\":10}\n\n\
event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":2,\"content_index\":0,\"delta\":\"Rust 2027 is out.\"}\n\n\
event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"output_index\":2,\"item\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Rust 2027 is out.\"}]}}\n\n\
event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":10,\"output_tokens\":3}}}\n\n";

#[tokio::test]
async fn built_in_web_calls_are_told_as_they_run_and_kept_as_they_came() {
    use low_types::{HostedPhase, WebAction};
    let (base, _) = serve(vec![sse(LIVE_SEARCH_STREAM)]).await;
    let p = OpenAiResponses::plan_route("chatgpt", &base, Arc::new(Tokens::default()));
    let events = events_of(&p, searching("gpt-6.2-sol")).await;
    let told: Vec<(u32, &str, HostedPhase, WebAction, &str)> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::HostedTool(c) => Some((
                c.index,
                c.search.id.as_str(),
                c.phase,
                c.search.action,
                c.search.query.as_str(),
            )),
            _ => None,
        })
        .collect();
    // Each as it starts (no query yet: the route says it only when done), as it searches,
    // then done with its query; `in_progress` and `completed` add nothing.
    assert_eq!(
        told,
        [
            (0, "ws_1", HostedPhase::Started, WebAction::Search, ""),
            (0, "ws_1", HostedPhase::Running, WebAction::Search, ""),
            (0, "ws_1", HostedPhase::Done, WebAction::Search, "rust news"),
            (1, "ws_2", HostedPhase::Started, WebAction::Search, ""),
            (1, "ws_2", HostedPhase::Running, WebAction::Search, ""),
            (
                1,
                "ws_2",
                HostedPhase::Done,
                WebAction::OpenPage,
                "https://blog.rust-lang.org/2027"
            ),
        ]
    );
    // Each done just before its block, both before the answer's text.
    let at = |f: &dyn Fn(&StreamEvent) -> bool| events.iter().position(f).unwrap();
    let done_1 = at(
        &|e| matches!(e, StreamEvent::HostedTool(c) if c.search.id == "ws_1" && c.phase == HostedPhase::Done),
    );
    let stop_0 = at(&|e| matches!(e, StreamEvent::BlockStop { index: 0, .. }));
    let started_2 = at(&|e| matches!(e, StreamEvent::HostedTool(c) if c.search.id == "ws_2"));
    let text = at(&|e| matches!(e, StreamEvent::TextDelta { .. }));
    assert_eq!(stop_0, done_1 + 1);
    assert!(stop_0 < started_2 && started_2 < text);
    // The blocks are the items as they came, byte for byte, as before.
    let blocks: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::BlockStop { block, .. } => Some(serde_json::to_string(block).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(
        blocks,
        [
            r#"{"type":"opaque","origin":"open_ai_responses","raw":"{\"action\":{\"query\":\"rust news\",\"type\":\"search\"},\"id\":\"ws_1\",\"status\":\"completed\",\"type\":\"web_search_call\"}"}"#,
            r#"{"type":"opaque","origin":"open_ai_responses","raw":"{\"action\":{\"type\":\"open_page\",\"url\":\"https://blog.rust-lang.org/2027\"},\"id\":\"ws_2\",\"status\":\"completed\",\"type\":\"web_search_call\"}"}"#,
            r#"{"type":"text","text":"Rust 2027 is out."}"#,
        ]
    );
    // Done is the search the answer keeps.
    let content: Vec<low_types::ContentBlock> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::BlockStop { block, .. } => Some(block.clone()),
            _ => None,
        })
        .collect();
    let kept = low_types::search::web_searches(&content);
    let done: Vec<&low_types::WebSearch> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::HostedTool(c) if c.phase == HostedPhase::Done => Some(&c.search),
            _ => None,
        })
        .collect();
    assert_eq!(kept.iter().map(|(_, s)| s).collect::<Vec<_>>(), done);
}
