//! The ChatGPT plan route's request constraints, one test each, checked on the body
//! [`build_body`] produces (OpenAI's "Preview limitations" for this route).

use low_providers::ChatRequest;
use low_providers::responses::{BodyOptions, FORBIDDEN_FIELDS, NAMESPACE, build_body};
use low_types::{
    ContentBlock, Message, ProviderKind, ReasoningConfig, ReasoningLevel, ResultPart, Role,
    Sampling, ToolSpec,
};
use serde_json::{Value, json};
use std::sync::Arc;

/// The top-level fields LOW may send on this route.
const ALLOWED: [&str; 9] = [
    "model",
    "instructions",
    "input",
    "tools",
    "reasoning",
    "include",
    "store",
    "stream",
    "prompt_cache_key",
];

fn tool(name: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: format!("{name} a file"),
        input_schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
    }
}

/// A request with everything set: a system prompt, tools, history with tool calls and
/// reasoning of two origins, a mid-conversation system message, images, sampling, an
/// output cap and every forbidden field in `extra`.
fn full_request() -> ChatRequest {
    let reasoning_item = json!({"type": "reasoning", "summary": [{"type": "summary_text",
        "text": "Look first."}], "encrypted_content": "gAAAA-enc"})
    .to_string();
    let mut r = ChatRequest::simple(
        "gpt-6.2-sol",
        vec![
            Message::user_text("Read a.rs"),
            Message::new(
                Role::Assistant,
                vec![
                    ContentBlock::Thinking {
                        text: "Look first.".into(),
                        signature: Some(reasoning_item),
                        origin: ProviderKind::OpenAiResponses,
                    },
                    ContentBlock::Thinking {
                        text: "anthropic thought".into(),
                        signature: Some("sig".into()),
                        origin: ProviderKind::Anthropic,
                    },
                    ContentBlock::Opaque {
                        origin: ProviderKind::Anthropic,
                        raw: r#"{"type":"redacted_thinking","data":"x"}"#.into(),
                    },
                    ContentBlock::Text {
                        text: "Reading.".into(),
                    },
                    ContentBlock::ToolUse {
                        id: "call_1".into(),
                        name: "read".into(),
                        input: json!({"path": "a.rs"}),
                        raw: Some("{\"path\":\"a.rs\"}".into()),
                    },
                    ContentBlock::ToolUse {
                        id: "call_2".into(),
                        name: "grep".into(),
                        input: json!({"path": "b.rs"}),
                        raw: None,
                    },
                ],
            ),
            Message::new(
                Role::User,
                vec![
                    ContentBlock::ToolResult {
                        tool_use_id: "call_1".into(),
                        content: vec![
                            ResultPart::text("fn main() {}"),
                            ResultPart::Image {
                                media_type: "image/png".into(),
                                data: "iVBOR".into(),
                            },
                        ],
                        is_error: false,
                    },
                    ContentBlock::ToolResult {
                        tool_use_id: "call_2".into(),
                        content: vec![ResultPart::text("no such file")],
                        is_error: true,
                    },
                ],
            ),
            Message::new(
                Role::System,
                vec![ContentBlock::Text {
                    text: "Plan mode is on.".into(),
                }],
            ),
            Message::new(
                Role::User,
                vec![
                    ContentBlock::Text {
                        text: "What is this?".into(),
                    },
                    ContentBlock::Image {
                        media_type: "image/jpeg".into(),
                        data: "/9j/".into(),
                    },
                ],
            ),
        ],
    );
    r.system = Arc::from("You are LOW.");
    r.tools = Arc::from(vec![tool("read"), tool("grep")]);
    r.reasoning = ReasoningConfig {
        level: Some(ReasoningLevel::Medium),
    };
    r.sampling = Some(Sampling {
        temperature: Some(0.2),
        top_p: Some(0.9),
        top_k: Some(40),
        min_p: Some(0.05),
        presence_penalty: Some(1.0),
    });
    r.max_output = 8192;
    r.echo_reasoning = true;
    for f in FORBIDDEN_FIELDS {
        r.extra.insert(f.to_string(), json!("x"));
    }
    r.extra.insert("chat_template_kwargs".into(), json!({}));
    r.cache_key = Some(low_providers::cache_key("20261129-0930-abc123"));
    r
}

fn body() -> Value {
    build_body(&full_request(), &BodyOptions::default())
}

fn input(b: &Value) -> &Vec<Value> {
    b["input"].as_array().expect("input is an array")
}

/// Every object anywhere in `v`.
fn objects(v: &Value) -> Vec<&serde_json::Map<String, Value>> {
    let mut out = Vec::new();
    match v {
        Value::Object(o) => {
            out.push(o);
            for x in o.values() {
                out.extend(objects(x));
            }
        }
        Value::Array(a) => {
            for x in a {
                out.extend(objects(x));
            }
        }
        _ => {}
    }
    out
}

#[test]
fn store_is_false() {
    assert_eq!(body()["store"], json!(false));
    let bare = build_body(
        &ChatRequest::simple("m", vec![Message::user_text("hi")]),
        &BodyOptions::default(),
    );
    assert_eq!(bare["store"], json!(false));
}

#[test]
fn stream_is_true() {
    assert_eq!(body()["stream"], json!(true));
    let bare = build_body(
        &ChatRequest::simple("m", vec![Message::user_text("hi")]),
        &BodyOptions {
            encrypted_reasoning: false,
            reasoning_summary: false,
            ..Default::default()
        },
    );
    assert_eq!(bare["stream"], json!(true));
}

#[test]
fn input_is_an_array_even_for_one_message() {
    let b = build_body(
        &ChatRequest::simple("m", vec![Message::user_text("Say exactly: Hello, world!")]),
        &BodyOptions::default(),
    );
    assert_eq!(
        b["input"],
        json!([{"role": "user", "content": "Say exactly: Hello, world!"}])
    );
    assert!(body()["input"].is_array());
}

#[test]
fn no_forbidden_field_for_any_request() {
    let b = body();
    let o = b.as_object().unwrap();
    for f in FORBIDDEN_FIELDS {
        assert!(!o.contains_key(f), "`{f}` was sent: {b}");
    }
    for k in o.keys() {
        assert!(ALLOWED.contains(&k.as_str()), "unexpected field `{k}`");
    }
    // Neither sampling, an output cap nor `extra` comes through in any spelling.
    for k in [
        "top_k",
        "min_p",
        "presence_penalty",
        "max_tokens",
        "max_completion_tokens",
        "chat_template_kwargs",
    ] {
        assert!(!o.contains_key(k), "`{k}` was sent");
    }
}

#[test]
fn no_previous_response_id() {
    let b = body();
    assert!(b.get("previous_response_id").is_none());
    assert!(b.get("conversation").is_none());
    // The history travels in `input` instead.
    assert!(input(&b).len() > 4);
}

#[test]
fn no_system_role_item_anywhere() {
    let b = body();
    for o in objects(&b) {
        assert_ne!(o.get("role"), Some(&json!("system")), "a system item: {b}");
    }
    assert_eq!(b["instructions"], "You are LOW.");
    // The mid-conversation system message is a developer message.
    let dev: Vec<&Value> = input(&b)
        .iter()
        .filter(|i| i["role"] == "developer")
        .collect();
    assert_eq!(
        dev,
        [&json!({"type": "message", "role": "developer", "content": "Plan mode is on."})]
    );
}

#[test]
fn empty_system_prompt_sends_no_instructions() {
    let b = build_body(
        &ChatRequest::simple("m", vec![Message::user_text("hi")]),
        &BodyOptions::default(),
    );
    assert!(b.get("instructions").is_none());
}

#[test]
fn every_function_sits_inside_the_namespace() {
    let b = body();
    let tools = b["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1, "one namespace and nothing else");
    let ns = &tools[0];
    assert_eq!(ns["type"], "namespace");
    assert_eq!(ns["name"], NAMESPACE);
    assert_eq!(NAMESPACE, "low");
    assert!(ns["description"].as_str().is_some_and(|d| !d.is_empty()));
    let fns = ns["tools"].as_array().unwrap();
    let names: Vec<&str> = fns.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["read", "grep"]);
    for f in fns {
        assert_eq!(f["type"], "function");
        assert_eq!(f["strict"], false);
        assert_eq!(f["parameters"]["type"], "object");
    }
}

#[test]
fn no_tools_means_no_tools_field() {
    let b = build_body(
        &ChatRequest::simple("m", vec![Message::user_text("hi")]),
        &BodyOptions::default(),
    );
    assert!(b.get("tools").is_none());
}

#[test]
fn no_hosted_tool() {
    let b = body();
    let hosted = [
        "web_search",
        "web_search_preview",
        "image_generation",
        "file_search",
        "code_interpreter",
        "computer_use_preview",
        "computer_use",
        "mcp",
        "tool_search",
        "programmatic_tool_calling",
        "local_shell",
    ];
    let top = b["tools"].as_array().unwrap();
    let inner = top[0]["tools"].as_array().unwrap();
    for t in top.iter().chain(inner) {
        let ty = t["type"].as_str().unwrap_or("");
        assert!(
            ty == "namespace" || ty == "function",
            "a `{ty}` tool was sent"
        );
        assert!(!hosted.contains(&ty));
    }
}

#[test]
fn no_defer_loading_tool_choice_or_parallel_calls() {
    let b = body();
    for o in objects(&b) {
        assert!(!o.contains_key("defer_loading"), "{b}");
    }
    assert!(b.get("tool_choice").is_none());
    assert!(b.get("parallel_tool_calls").is_none());
}

#[test]
fn history_becomes_input_items() {
    let b = body();
    let items = input(&b);
    assert_eq!(items[0], json!({"role": "user", "content": "Read a.rs"}));
    // This adapter's reasoning goes back as it came; the Anthropic blocks do not.
    assert_eq!(
        items[1],
        json!({"type": "reasoning", "summary": [{"type": "summary_text", "text": "Look first."}],
            "encrypted_content": "gAAAA-enc"})
    );
    assert_eq!(
        items[2],
        json!({"role": "assistant", "content": "Reading."})
    );
    assert_eq!(
        items[3],
        json!({"type": "function_call", "call_id": "call_1", "name": "read",
            "arguments": "{\"path\":\"a.rs\"}"})
    );
    assert_eq!(
        items[4],
        json!({"type": "function_call", "call_id": "call_2", "name": "grep",
            "arguments": "{\"path\":\"b.rs\"}"})
    );
    assert_eq!(
        items[5],
        json!({"type": "function_call_output", "call_id": "call_1", "output": "fn main() {}"})
    );
    assert_eq!(
        items[6],
        json!({"type": "function_call_output", "call_id": "call_2",
            "output": "Error: no such file"})
    );
    // The result's image follows the outputs as a user item.
    assert_eq!(
        items[7],
        json!({"role": "user", "content": [{"type": "input_image",
            "image_url": "data:image/png;base64,iVBOR", "detail": "auto"}]})
    );
    assert_eq!(items[8]["role"], "developer");
    assert_eq!(
        items[9],
        json!({"role": "user", "content": [
            {"type": "input_text", "text": "What is this?"},
            {"type": "input_image", "image_url": "data:image/jpeg;base64,/9j/", "detail": "auto"}]})
    );
    assert_eq!(items.len(), 10);
    let text = b.to_string();
    assert!(!text.contains("anthropic thought") && !text.contains("redacted_thinking"));
}

#[test]
fn a_trailing_reasoning_item_is_dropped() {
    let item = json!({"type": "reasoning", "summary": [], "encrypted_content": "enc"}).to_string();
    let mut r = ChatRequest::simple(
        "m",
        vec![
            Message::user_text("hi"),
            Message::new(
                Role::Assistant,
                vec![ContentBlock::Opaque {
                    origin: ProviderKind::OpenAiResponses,
                    raw: item,
                }],
            ),
        ],
    );
    r.echo_reasoning = true;
    let b = build_body(&r, &BodyOptions::default());
    assert_eq!(b["input"], json!([{"role": "user", "content": "hi"}]));
}

#[test]
fn reasoning_is_not_replayed_without_its_encrypted_content() {
    let mut r = full_request();
    r.echo_reasoning = false;
    let b = build_body(&r, &BodyOptions::default());
    assert!(!input(&b).iter().any(|i| i["type"] == "reasoning"));
    // With `include` dropped the server cannot read a replayed item: none is sent.
    let b = build_body(
        &full_request(),
        &BodyOptions {
            encrypted_reasoning: false,
            reasoning_summary: true,
            ..Default::default()
        },
    );
    assert!(!input(&b).iter().any(|i| i["type"] == "reasoning"));
}

#[test]
fn reasoning_options_and_effort() {
    let b = body();
    assert_eq!(b["include"], json!(["reasoning.encrypted_content"]));
    assert_eq!(
        b["reasoning"],
        json!({"effort": "medium", "summary": "auto"})
    );

    let off = build_body(
        &full_request(),
        &BodyOptions {
            encrypted_reasoning: false,
            reasoning_summary: false,
            ..Default::default()
        },
    );
    assert!(off.get("include").is_none());
    assert_eq!(off["reasoning"], json!({"effort": "medium"}));

    let mut r = full_request();
    for (level, word) in [
        (ReasoningLevel::Low, Some("low")),
        (ReasoningLevel::High, Some("high")),
        (ReasoningLevel::XHigh, Some("high")),
        (ReasoningLevel::Max, Some("high")),
        (ReasoningLevel::Off, None),
    ] {
        r.reasoning.level = Some(level);
        let b = build_body(&r, &BodyOptions::default());
        assert_eq!(
            b.pointer("/reasoning/effort").and_then(Value::as_str),
            word,
            "{level}"
        );
    }
    // Off sends no reasoning settings at all; no level sends only the summary.
    r.reasoning.level = Some(ReasoningLevel::Off);
    assert!(
        build_body(&r, &BodyOptions::default())
            .get("reasoning")
            .is_none()
    );
    r.reasoning.level = None;
    assert_eq!(
        build_body(&r, &BodyOptions::default())["reasoning"],
        json!({"summary": "auto"})
    );
}

#[test]
fn the_body_is_deterministic() {
    let a = serde_json::to_string(&body()).unwrap();
    let b = serde_json::to_string(&body()).unwrap();
    assert_eq!(a, b);
}

#[test]
fn the_cache_key_is_the_sessions_and_never_names_the_user() {
    let b = body();
    let key = b["prompt_cache_key"].as_str().expect("a cache key is sent");
    assert_eq!(key, low_providers::cache_key("20261129-0930-abc123"));
    assert!(key.starts_with("low-") && key.len() == 20, "{key}");
    assert!(!key.contains("20261129"), "a hash, not the session id");
    // Stable within a session, different across sessions.
    assert_eq!(body()["prompt_cache_key"], b["prompt_cache_key"]);
    assert_ne!(
        low_providers::cache_key("20261129-0930-abc123"),
        low_providers::cache_key("20261129-0930-abc124")
    );
    // The retention setting the route refuses is never sent with it.
    assert!(b.get("prompt_cache_retention").is_none());
    assert!(b.get("user").is_none() && b.get("safety_identifier").is_none());
}

#[test]
fn no_cache_key_without_one_or_once_refused() {
    let bare = build_body(
        &ChatRequest::simple("m", vec![Message::user_text("hi")]),
        &BodyOptions::default(),
    );
    assert!(bare.get("prompt_cache_key").is_none());
    let refused = build_body(
        &full_request(),
        &BodyOptions {
            cache_key: false,
            ..Default::default()
        },
    );
    assert!(refused.get("prompt_cache_key").is_none());
    assert_eq!(refused["store"], json!(false));
}

/// The next turn of [`full_request`]: the answer to the last message, a tool call with
/// reasoning before it, its result and a new user message, all appended.
fn next_turn() -> ChatRequest {
    let mut r = full_request();
    let reasoning =
        json!({"type": "reasoning", "summary": [], "encrypted_content": "gAAAA-two"}).to_string();
    let mut msgs = r.messages.to_vec();
    msgs.push(Message::new(
        Role::Assistant,
        vec![
            ContentBlock::Opaque {
                origin: ProviderKind::OpenAiResponses,
                raw: reasoning,
            },
            ContentBlock::ToolUse {
                id: "call_3".into(),
                name: "read".into(),
                input: json!({"path": "c.rs"}),
                raw: Some("{\"path\":\"c.rs\"}".into()),
            },
        ],
    ));
    msgs.push(Message::new(
        Role::User,
        vec![ContentBlock::ToolResult {
            tool_use_id: "call_3".into(),
            content: vec![ResultPart::text("struct C;")],
            is_error: false,
        }],
    ));
    msgs.push(Message::user_text("Thanks."));
    r.messages = Arc::from(msgs);
    r
}

#[test]
fn consecutive_turns_share_a_byte_identical_prefix() {
    let one = body();
    let two = build_body(&next_turn(), &BodyOptions::default());
    // Everything but the conversation is the same, byte for byte.
    let rest = |b: &Value| {
        let mut b = b.clone();
        b.as_object_mut().unwrap().remove("input");
        serde_json::to_string(&b).unwrap()
    };
    assert_eq!(rest(&one), rest(&two));
    // The first turn's items, replayed reasoning included, open the second's unchanged.
    let (a, b) = (input(&one), input(&two));
    assert!(b.len() > a.len());
    for (x, y) in a.iter().zip(b) {
        assert_eq!(
            serde_json::to_string(x).unwrap(),
            serde_json::to_string(y).unwrap()
        );
    }
    assert!(b.iter().any(|i| i["encrypted_content"] == "gAAAA-two"));
    // So the serialised bodies agree up to the end of the first turn's last item.
    let s1 = serde_json::to_string(&one).unwrap();
    let s2 = serde_json::to_string(&two).unwrap();
    let items = serde_json::to_string(&one["input"]).unwrap();
    let items = items.strip_suffix(']').unwrap();
    let end = s1.find(items).unwrap() + items.len();
    assert_eq!(s1[..end], s2[..end]);
}
