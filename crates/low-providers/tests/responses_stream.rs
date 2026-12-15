//! Recorded Responses API event streams through [`ResponsesStream`], and the error
//! answers through [`classify`].

use low_providers::ProviderError;
use low_providers::responses::{ResponsesStream, classify, parse_models};
use low_providers::sse::SseParser;
use low_types::{
    BlockKind, CHATGPT_USAGE_URL, ContentBlock, ProviderKind, StopReason, StreamEvent,
};
use serde_json::{Value, json};

/// A turn with a reasoning summary, text and two tool calls (shape of the public
/// Responses streaming events).
pub const TEXT_REASONING_TOOLS: &str = r#"event: response.created
data: {"type":"response.created","sequence_number":0,"response":{"id":"resp_1","object":"response","status":"in_progress","model":"gpt-6.2-sol","output":[]}}

event: response.in_progress
data: {"type":"response.in_progress","sequence_number":1,"response":{"id":"resp_1","status":"in_progress"}}

event: response.output_item.added
data: {"type":"response.output_item.added","sequence_number":2,"output_index":0,"item":{"id":"rs_1","type":"reasoning","summary":[]}}

event: response.reasoning_summary_part.added
data: {"type":"response.reasoning_summary_part.added","sequence_number":3,"item_id":"rs_1","output_index":0,"summary_index":0,"part":{"type":"summary_text","text":""}}

event: response.reasoning_summary_text.delta
data: {"type":"response.reasoning_summary_text.delta","sequence_number":4,"item_id":"rs_1","output_index":0,"summary_index":0,"delta":"Look at "}

event: response.reasoning_summary_text.delta
data: {"type":"response.reasoning_summary_text.delta","sequence_number":5,"item_id":"rs_1","output_index":0,"summary_index":0,"delta":"both files."}

event: response.reasoning_summary_text.delta
data: {"type":"response.reasoning_summary_text.delta","sequence_number":6,"item_id":"rs_1","output_index":0,"summary_index":1,"delta":"Then answer."}

event: response.output_item.done
data: {"type":"response.output_item.done","sequence_number":7,"output_index":0,"item":{"id":"rs_1","type":"reasoning","summary":[{"type":"summary_text","text":"Look at both files."},{"type":"summary_text","text":"Then answer."}],"encrypted_content":"gAAAA-enc-1"}}

event: response.output_item.added
data: {"type":"response.output_item.added","sequence_number":8,"output_index":1,"item":{"id":"msg_1","type":"message","status":"in_progress","role":"assistant","content":[]}}

event: response.content_part.added
data: {"type":"response.content_part.added","sequence_number":9,"item_id":"msg_1","output_index":1,"content_index":0,"part":{"type":"output_text","text":"","annotations":[]}}

event: response.output_text.delta
data: {"type":"response.output_text.delta","sequence_number":10,"item_id":"msg_1","output_index":1,"content_index":0,"delta":"Héllo, "}

event: response.output_text.delta
data: {"type":"response.output_text.delta","sequence_number":11,"item_id":"msg_1","output_index":1,"content_index":0,"delta":"reading ✓"}

event: response.output_text.done
data: {"type":"response.output_text.done","sequence_number":12,"item_id":"msg_1","output_index":1,"content_index":0,"text":"Héllo, reading ✓"}

event: response.output_item.done
data: {"type":"response.output_item.done","sequence_number":13,"output_index":1,"item":{"id":"msg_1","type":"message","status":"completed","role":"assistant","content":[{"type":"output_text","text":"Héllo, reading ✓","annotations":[]}]}}

event: response.output_item.added
data: {"type":"response.output_item.added","sequence_number":14,"output_index":2,"item":{"id":"fc_1","type":"function_call","status":"in_progress","call_id":"call_A","name":"read","arguments":""}}

event: response.function_call_arguments.delta
data: {"type":"response.function_call_arguments.delta","sequence_number":15,"item_id":"fc_1","output_index":2,"delta":"{\"path\":"}

event: response.function_call_arguments.delta
data: {"type":"response.function_call_arguments.delta","sequence_number":16,"item_id":"fc_1","output_index":2,"delta":"\"a.rs\"}"}

event: response.function_call_arguments.done
data: {"type":"response.function_call_arguments.done","sequence_number":17,"item_id":"fc_1","output_index":2,"arguments":"{\"path\":\"a.rs\"}"}

event: response.output_item.done
data: {"type":"response.output_item.done","sequence_number":18,"output_index":2,"item":{"id":"fc_1","type":"function_call","status":"completed","call_id":"call_A","name":"read","arguments":"{\"path\":\"a.rs\"}"}}

event: response.output_item.added
data: {"type":"response.output_item.added","sequence_number":19,"output_index":3,"item":{"id":"fc_2","type":"function_call","status":"in_progress","call_id":"call_B","name":"grep","arguments":""}}

event: response.function_call_arguments.delta
data: {"type":"response.function_call_arguments.delta","sequence_number":20,"item_id":"fc_2","output_index":3,"delta":"{\"pattern\":\"fn\"}"}

event: response.output_item.done
data: {"type":"response.output_item.done","sequence_number":21,"output_index":3,"item":{"id":"fc_2","type":"function_call","status":"completed","call_id":"call_B","name":"grep","arguments":"{\"pattern\":\"fn\"}"}}

event: response.completed
data: {"type":"response.completed","sequence_number":22,"response":{"id":"resp_1","status":"completed","model":"gpt-6.2-sol","usage":{"input_tokens":1200,"input_tokens_details":{"cached_tokens":1000},"output_tokens":90,"output_tokens_details":{"reasoning_tokens":40},"total_tokens":1290}}}

"#;

/// A plain answer, with reasoning that has no summary (encrypted content only).
pub const TEXT_ONLY: &str = r#"event: response.created
data: {"type":"response.created","response":{"id":"resp_2","model":"gpt-6.1-sol"}}

event: response.output_item.added
data: {"type":"response.output_item.added","output_index":0,"item":{"id":"rs_2","type":"reasoning","summary":[]}}

event: response.output_item.done
data: {"type":"response.output_item.done","output_index":0,"item":{"id":"rs_2","type":"reasoning","summary":[],"encrypted_content":"gAAAA-enc-2"}}

event: response.output_text.delta
data: {"type":"response.output_text.delta","output_index":1,"content_index":0,"delta":"Hello, world!"}

event: response.output_item.done
data: {"type":"response.output_item.done","output_index":1,"item":{"id":"msg_2","type":"message","role":"assistant","content":[{"type":"output_text","text":"Hello, world!"}]}}

event: response.completed
data: {"type":"response.completed","response":{"id":"resp_2","status":"completed","usage":{"input_tokens":12,"output_tokens":4}}}

"#;

pub const INCOMPLETE: &str = r#"event: response.created
data: {"type":"response.created","response":{"id":"resp_3","model":"gpt-6.2-sol"}}

event: response.output_text.delta
data: {"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"A long ans"}

event: response.output_item.added
data: {"type":"response.output_item.added","output_index":1,"item":{"type":"function_call","call_id":"call_X","name":"read","arguments":""}}

event: response.function_call_arguments.delta
data: {"type":"response.function_call_arguments.delta","output_index":1,"delta":"{\"pa"}

event: response.incomplete
data: {"type":"response.incomplete","response":{"id":"resp_3","status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"usage":{"input_tokens":50,"output_tokens":4000}}}

"#;

/// The plan's usage limit, reached after the answer started.
pub const FAILED_LIMIT: &str = r#"event: response.created
data: {"type":"response.created","response":{"id":"resp_4","model":"gpt-6.2-sol"}}

event: response.output_text.delta
data: {"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"Partial"}

event: response.failed
data: {"type":"response.failed","response":{"id":"resp_4","status":"failed","error":{"code":"subscription_sharing_usage_limit_exceeded","message":"Usage limit exceeded."}}}

"#;

/// Cut off: no terminal event.
pub const CUT_OFF: &str = r#"event: response.created
data: {"type":"response.created","response":{"id":"resp_5","model":"gpt-6.2-sol"}}

event: response.output_text.delta
data: {"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"Half"}

"#;

/// Feed a recorded stream in `split`-byte chunks. The events, whether a terminal event
/// came, and the error if one did.
fn run_split(sse: &str, split: usize) -> (Vec<StreamEvent>, bool, Option<ProviderError>) {
    let mut parser = SseParser::new();
    let mut st = ResponsesStream::new("gpt-6.2-sol");
    let mut out = Vec::new();
    let mut events = Vec::new();
    for chunk in sse.as_bytes().chunks(split) {
        events.extend(parser.push(chunk));
    }
    events.extend(parser.finish());
    for ev in events {
        let v: Value = serde_json::from_str(&ev.data).unwrap();
        assert_eq!(ev.event.as_deref(), v["type"].as_str());
        match st.on_event(&v, &mut out) {
            Ok(true) => return (out, true, None),
            Ok(false) => {}
            Err(e) => return (out, false, Some(e)),
        }
    }
    (out, false, None)
}

fn run(sse: &str) -> (Vec<StreamEvent>, bool, Option<ProviderError>) {
    run_split(sse, sse.len())
}

fn stops(ev: &[StreamEvent]) -> Vec<(u32, &ContentBlock)> {
    ev.iter()
        .filter_map(|e| match e {
            StreamEvent::BlockStop { index, block } => Some((*index, block)),
            _ => None,
        })
        .collect()
}

#[test]
fn text_reasoning_two_tool_calls_and_usage() {
    let (ev, done, err) = run(TEXT_REASONING_TOOLS);
    assert!(done && err.is_none());
    assert_eq!(
        ev[0],
        StreamEvent::Started {
            model: "gpt-6.2-sol".into(),
            notes: false,
        }
    );
    // Starts: thinking, text, then each call by its call id.
    let starts: Vec<&BlockKind> = ev
        .iter()
        .filter_map(|e| match e {
            StreamEvent::BlockStart { kind, .. } => Some(kind),
            _ => None,
        })
        .collect();
    assert_eq!(
        starts,
        [
            &BlockKind::Thinking,
            &BlockKind::Text,
            &BlockKind::ToolUse {
                id: "call_A".into(),
                name: "read".into()
            },
            &BlockKind::ToolUse {
                id: "call_B".into(),
                name: "grep".into()
            },
        ]
    );
    let thinking: String = ev
        .iter()
        .filter_map(|e| match e {
            StreamEvent::ThinkingDelta { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(thinking, "Look at both files.\n\nThen answer.");
    let text: String = ev
        .iter()
        .filter_map(|e| match e {
            StreamEvent::TextDelta { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Héllo, reading ✓");
    let tool_json: String = ev
        .iter()
        .filter_map(|e| match e {
            StreamEvent::ToolInputDelta { index: 2, json } => Some(json.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(tool_json, "{\"path\":\"a.rs\"}");

    let blocks = stops(&ev);
    assert_eq!(blocks.len(), 4);
    match blocks[0] {
        (
            0,
            ContentBlock::Thinking {
                text,
                signature: Some(sig),
                origin: ProviderKind::OpenAiResponses,
            },
        ) => {
            assert_eq!(text, "Look at both files.\n\nThen answer.");
            let item: Value = serde_json::from_str(sig).unwrap();
            assert_eq!(item["encrypted_content"], "gAAAA-enc-1");
            assert_eq!(item["type"], "reasoning");
            assert!(item.get("id").is_none(), "no server id is kept: {item}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        blocks[1],
        (
            1,
            &ContentBlock::Text {
                text: "Héllo, reading ✓".into()
            }
        )
    );
    assert_eq!(
        blocks[2],
        (
            2,
            &ContentBlock::ToolUse {
                id: "call_A".into(),
                name: "read".into(),
                input: json!({"path": "a.rs"}),
                raw: Some("{\"path\":\"a.rs\"}".into()),
            }
        )
    );
    assert!(
        matches!(blocks[3], (3, ContentBlock::ToolUse { id, input, .. }) if id == "call_B" && input["pattern"] == "fn")
    );
    match ev.last().unwrap() {
        StreamEvent::Finished {
            stop, usage, notes, ..
        } => {
            assert_eq!(*stop, StopReason::ToolUse);
            assert_eq!(usage.input, 200);
            assert_eq!(usage.cache_read, 1000);
            assert_eq!(usage.output, 90);
            assert_eq!(usage.reasoning, Some(40));
            assert!(notes.is_empty());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn any_chunking_gives_the_same_events() {
    let whole: Vec<String> = run(TEXT_REASONING_TOOLS)
        .0
        .iter()
        .map(|e| match e {
            // Timings are wall clock.
            StreamEvent::Finished { stop, usage, .. } => format!("{stop:?}{usage:?}"),
            e => format!("{e:?}"),
        })
        .collect();
    for split in [1, 3, 7, 64, 333] {
        let got: Vec<String> = run_split(TEXT_REASONING_TOOLS, split)
            .0
            .iter()
            .map(|e| match e {
                StreamEvent::Finished { stop, usage, .. } => format!("{stop:?}{usage:?}"),
                e => format!("{e:?}"),
            })
            .collect();
        assert_eq!(got, whole, "split {split}");
    }
}

#[test]
fn reasoning_without_a_summary_is_kept_opaque_and_text_ends_the_turn() {
    let (ev, done, _) = run(TEXT_ONLY);
    assert!(done);
    assert_eq!(
        ev[0],
        StreamEvent::Started {
            model: "gpt-6.1-sol".into(),
            notes: false,
        }
    );
    let blocks = stops(&ev);
    match blocks[0] {
        (
            0,
            ContentBlock::Opaque {
                origin: ProviderKind::OpenAiResponses,
                raw,
            },
        ) => assert!(raw.contains("gAAAA-enc-2") && !raw.contains("rs_2")),
        other => panic!("{other:?}"),
    }
    // No start for the opaque block, as with Anthropic's redacted thinking.
    assert!(
        !ev.iter()
            .any(|e| matches!(e, StreamEvent::BlockStart { index: 0, .. }))
    );
    assert_eq!(
        blocks[1],
        (
            1,
            &ContentBlock::Text {
                text: "Hello, world!".into()
            }
        )
    );
    assert!(matches!(
        ev.last(),
        Some(StreamEvent::Finished { stop: StopReason::EndTurn, usage, .. }) if usage.input == 12 && usage.output == 4 && usage.reasoning.is_none()
    ));
}

#[test]
fn incomplete_stops_for_the_output_limit_and_runs_no_partial_call() {
    let (ev, done, err) = run(INCOMPLETE);
    assert!(done && err.is_none());
    let blocks = stops(&ev);
    assert_eq!(
        blocks,
        [(
            0,
            &ContentBlock::Text {
                text: "A long ans".into()
            }
        )]
    );
    assert!(matches!(
        ev.last(),
        Some(StreamEvent::Finished {
            stop: StopReason::MaxTokens,
            ..
        })
    ));

    for (reason, want) in [
        (
            "content_filter",
            StopReason::Refusal {
                category: Some("content_filter".into()),
            },
        ),
        (
            "something_new",
            StopReason::Other {
                detail: "something_new".into(),
            },
        ),
    ] {
        let mut st = ResponsesStream::new("m");
        let mut out = Vec::new();
        let ev = json!({"type": "response.incomplete",
            "response": {"incomplete_details": {"reason": reason}}});
        assert!(st.on_event(&ev, &mut out).unwrap());
        assert!(matches!(out.last(), Some(StreamEvent::Finished { stop, .. }) if *stop == want));
    }
}

#[test]
fn a_failed_response_with_the_limit_code_is_the_usage_notice() {
    let (_, done, err) = run(FAILED_LIMIT);
    assert!(!done);
    let err = err.expect("an error");
    assert!(!err.retryable(), "the usage limit is never retried");
    let text = err.to_string();
    assert!(
        text.starts_with(&format!(
            "Usage limit reached. Review your plan or app limit in ChatGPT settings: {CHATGPT_USAGE_URL}"
        )),
        "{text}"
    );
    assert!(text.contains("subscription_sharing_usage_limit_exceeded"));

    // `usage_unavailable` mid-stream is the temporary notice.
    let mut st = ResponsesStream::new("m");
    let ev = json!({"type": "response.failed", "response": {"error": {
        "code": "subscription_sharing_usage_unavailable", "message": "try later"}}});
    let e = st.on_event(&ev, &mut Vec::new()).unwrap_err();
    assert!(
        e.to_string()
            .contains("ChatGPT plan usage is temporarily unavailable. Your sign-in was kept.")
    );
}

#[test]
fn an_error_event_is_an_error() {
    let mut st = ResponsesStream::new("m");
    let ev = json!({"type": "error", "code": "server_error", "message": "boom", "param": null});
    let e = st.on_event(&ev, &mut Vec::new()).unwrap_err();
    assert!(e.to_string().contains("boom"), "{e}");
}

#[test]
fn a_cut_off_stream_has_no_terminal_event() {
    let (ev, done, err) = run(CUT_OFF);
    assert!(!done && err.is_none());
    assert!(!ev.iter().any(|e| matches!(e, StreamEvent::Finished { .. })));
}

#[test]
fn unknown_events_are_ignored() {
    let mut st = ResponsesStream::new("m");
    let mut out = Vec::new();
    for t in [
        "response.file_search_call.searching",
        "response.content_part.done",
        "response.something_new",
    ] {
        assert!(!st.on_event(&json!({"type": t}), &mut out).unwrap());
    }
    assert!(out.is_empty());
}

// --- classify ---------------------------------------------------------------------

fn err_body(code: &str, message: &str) -> String {
    json!({"error": {"type": "invalid_request_error", "code": code, "message": message, "param": null}})
        .to_string()
}

#[test]
fn a_401_is_an_auth_error_that_keeps_the_sign_in() {
    let e = classify(
        401,
        &err_body("subscription_sharing_invalid_user", "invalid"),
        None,
        Some("req_401"),
    );
    assert!(matches!(e, ProviderError::SignIn(_)));
    let t = e.to_string();
    assert!(
        t.starts_with(
            "OpenAI could not validate this ChatGPT account for plan use. Your sign-in was kept."
        ),
        "no prefix: {t}"
    );
    assert!(t.contains("HTTP 401") && t.contains("req_401"), "{t}");
    assert!(!e.retryable());
}

#[test]
fn each_403_code_has_its_notice() {
    let cases = [
        (
            "subscription_sharing_user_not_eligible",
            "Your ChatGPT plan can't be used in LOW for this account, workspace or policy. Use another account or an API key.",
        ),
        (
            "chatpass_v2_scope_not_authorized",
            "This sign-in doesn't authorise ChatGPT plan use for LOW. Choose Enable ChatGPT plan usage.",
        ),
        (
            "chatpass_v2_invalid_authorization_context",
            "This sign-in doesn't authorise ChatGPT plan use for LOW. Choose Enable ChatGPT plan usage.",
        ),
        (
            "subscription_sharing_route_not_supported",
            "LOW sent a request this route does not support. Please report it.",
        ),
        (
            "something_else",
            "OpenAI refused this request (403): nope. This can be a policy or region restriction.",
        ),
    ];
    for (code, want) in cases {
        let e = classify(403, &err_body(code, "nope."), None, Some("req_9"));
        assert!(matches!(e, ProviderError::Other(_)), "{code}");
        assert!(!e.retryable(), "{code}");
        let t = e.to_string();
        assert!(t.starts_with(want), "{code}: {t}");
        assert!(t.contains("HTTP 403") && t.contains("request req_9"), "{t}");
    }
}

#[test]
fn a_detail_body_is_diagnostic_text() {
    let e = classify(
        403,
        r#"{"detail":"Region not supported"}"#,
        None,
        Some("req_d"),
    );
    assert_eq!(
        e.to_string(),
        "OpenAI refused this request (403): Region not supported. This can be a policy or region restriction. (HTTP 403, request req_d)"
    );
    // Before admission a 503 may carry only `detail`: still the temporary notice, retried.
    let e = classify(503, r#"{"detail":"not enabled"}"#, Some(4), None);
    assert!(e.retryable());
    assert_eq!(e.retry_after_secs(), Some(4));
    assert!(
        e.to_string()
            .contains("ChatGPT plan usage is temporarily unavailable")
    );
}

#[test]
fn the_limit_429_is_not_retried_but_a_plain_429_is() {
    let e = classify(
        429,
        &err_body("subscription_sharing_usage_limit_exceeded", "limit"),
        Some(60),
        Some("req_l"),
    );
    assert!(!e.retryable());
    assert!(e.to_string().contains(CHATGPT_USAGE_URL));
    assert!(!e.to_string().contains("resets"), "no reset time is shown");

    let plain = classify(
        429,
        &err_body("rate_limit_exceeded", "slow down"),
        Some(2),
        None,
    );
    assert!(plain.retryable());
    assert_eq!(plain.retry_after_secs(), Some(2));
}

#[test]
fn the_503_codes_are_retried() {
    for code in [
        "subscription_sharing_usage_unavailable",
        "subscription_sharing_user_unavailable",
    ] {
        let e = classify(503, &err_body(code, "x"), None, Some("req_5"));
        assert!(e.retryable(), "{code}");
        let t = e.to_string();
        assert!(
            t.contains("ChatGPT plan usage is temporarily unavailable. Your sign-in was kept."),
            "{t}"
        );
        assert!(t.contains(code) && t.contains("req_5"));
    }
}

#[test]
fn unsupported_capability_names_the_param() {
    let body = |param: &str| {
        json!({"error": {"code": "subscription_sharing_unsupported_capability",
            "message": "unsupported", "param": param}})
        .to_string()
    };
    let e = classify(400, &body("include"), None, None);
    assert!(!e.retryable());
    assert!(
        e.to_string()
            .starts_with("The ChatGPT plan route does not support `include`.")
    );
    let e = classify(400, &body("model"), None, None);
    assert!(
        e.to_string()
            .starts_with("This model isn't available on your plan; pick another.")
    );
}

#[test]
fn context_overflow_is_reported_as_such() {
    let e = classify(
        400,
        &err_body(
            "context_length_exceeded",
            "Your input exceeds the context window.",
        ),
        None,
        None,
    );
    assert!(matches!(e, ProviderError::ContextOverflow(_)));
}

#[test]
fn other_errors_keep_status_code_and_request_id() {
    let e = classify(500, &err_body("server_error", "oops"), None, Some("req_x"));
    assert!(e.retryable());
    assert_eq!(
        e.to_string(),
        "HTTP 500: oops (code server_error, request req_x)"
    );
    let e = classify(400, "not json at all", None, None);
    assert!(!e.retryable());
    assert!(e.to_string().contains("not json at all"));
}

// --- models -------------------------------------------------------------------------

#[test]
fn parse_models_keeps_listed_models_in_server_order() {
    let v = json!({"models": [
        {"slug": "gpt-6.2-sol", "display_name": "GPT-6.2 Sol", "visibility": "list", "context_window": 400000},
        {"slug": "gpt-hidden", "display_name": "Hidden", "visibility": "hide"},
        {"slug": "gpt-6.1-sol", "display_name": "GPT-6.1 Sol", "visibility": "list"},
        {"slug": "gpt-no-vis", "display_name": "No visibility"},
        {"display_name": "No slug", "visibility": "list"},
    ]});
    let m = parse_models(&v);
    let ids: Vec<(&str, &str)> = m.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect();
    assert_eq!(
        ids,
        [
            ("gpt-6.2-sol", "GPT-6.2 Sol"),
            ("gpt-6.1-sol", "GPT-6.1 Sol")
        ]
    );
    assert_eq!(m[0].context_window, 400_000);
    assert_eq!(m[1].context_window, 128_000);
    assert!(m.iter().all(|m| !m.caps.sampling));
    assert!(parse_models(&json!({"data": []})).is_empty());
}

#[test]
fn a_web_search_call_is_kept_opaque_with_its_id_and_replays_as_it_came() {
    use low_providers::ChatRequest;
    use low_providers::responses::{BodyOptions, build_body};
    use low_types::{Message, Role};
    let item = json!({"type": "web_search_call", "id": "ws_1", "status": "completed",
        "action": {"type": "search", "query": "winnow"}});
    let mut st = ResponsesStream::new("gpt-6.2-sol");
    let mut out = Vec::new();
    for e in [
        json!({"type": "response.created", "response": {"model": "gpt-6.2-sol"}}),
        json!({"type": "response.web_search_call.searching", "output_index": 0}),
        json!({"type": "response.output_item.done", "output_index": 0, "item": item}),
        json!({"type": "response.output_item.done", "output_index": 1, "item":
            {"type": "message", "role": "assistant",
             "content": [{"type": "output_text", "text": "Use winnow.",
                          "annotations": [{"type": "url_citation", "url": "https://example.com"}]}]}}),
        json!({"type": "response.completed", "response": {"usage": {"input_tokens": 9, "output_tokens": 2}}}),
    ] {
        st.on_event(&e, &mut out).unwrap();
    }
    let blocks: Vec<ContentBlock> = stops(&out).into_iter().map(|(_, b)| b.clone()).collect();
    let ContentBlock::Opaque { origin, raw } = &blocks[0] else {
        panic!("{blocks:?}");
    };
    assert_eq!(*origin, ProviderKind::OpenAiResponses);
    assert_eq!(serde_json::from_str::<Value>(raw).unwrap(), item);
    assert!(matches!(&blocks[1], ContentBlock::Text { text } if text == "Use winnow."));
    // Sent back as it came, without echoing reasoning.
    let req = ChatRequest::simple(
        "gpt-6.2-sol",
        vec![
            Message::user_text("Which parser crate?"),
            Message::new(Role::Assistant, blocks),
            Message::user_text("Thanks."),
        ],
    );
    let body = build_body(&req, &BodyOptions::default());
    assert_eq!(body["input"][1], item);
}

#[test]
fn the_plan_route_s_usage_says_whether_cache_writes_were_reported() {
    let usage = |u: Value| {
        let mut st = ResponsesStream::new("m");
        let mut out = Vec::new();
        st.on_event(
            &json!({"type": "response.completed", "response": {"usage": u}}),
            &mut out,
        )
        .unwrap();
        match out.pop() {
            Some(StreamEvent::Finished { usage, .. }) => usage,
            other => panic!("{other:?}"),
        }
    };
    let absent = usage(json!({"input_tokens": 100, "input_tokens_details": {"cached_tokens": 50}}));
    assert_eq!(
        (absent.cache_write, absent.cache_write_reported),
        (0, Some(false))
    );
    let present = usage(json!({"input_tokens": 100,
        "input_tokens_details": {"cached_tokens": 50, "cache_write_tokens": 20}}));
    assert_eq!(
        (present.cache_write, present.cache_write_reported),
        (20, Some(true))
    );
}

#[test]
fn parse_models_reads_each_models_efforts() {
    use low_types::{ReasoningKind, ReasoningLevel::*};
    let v = json!({"models": [
        {"slug": "a", "visibility": "list", "supported_reasoning_levels": [
            {"effort": "none", "description": "…"}, {"effort": "low", "description": "…"},
            {"effort": "minimal", "description": "…"}, {"effort": "xhigh", "description": "…"},
        ]},
        {"slug": "b", "visibility": "list", "supported_reasoning_levels": ["medium", "max"]},
        {"slug": "c", "visibility": "list"},
    ]});
    let levels: Vec<_> = parse_models(&v)
        .into_iter()
        .map(|m| match m.caps.reasoning {
            ReasoningKind::Effort { levels } => levels,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        levels,
        [
            vec![Off, Low, XHigh],
            vec![Medium, Max],
            vec![Low, Medium, High]
        ]
    );
}
