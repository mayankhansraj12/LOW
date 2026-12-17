//! The ChatGPT plan route's request constraints, one test each, checked on the body
//! [`build_body`] produces (OpenAI's "Preview limitations" for this route).

use low_providers::ChatRequest;
use low_providers::responses::{BodyOptions, Efforts, FORBIDDEN_FIELDS, NAMESPACE, build_body};
use low_types::{
    ContentBlock, Message, ProviderKind, ReasoningConfig, ReasoningLevel, ResultPart, Role,
    Sampling, ToolSpec,
};
use serde_json::{Value, json};
use std::sync::Arc;

/// The top-level fields LOW may send on this route.
const ALLOWED: [&str; 9] = [
    "model",
    "input",
    "tools",
    "reasoning",
    "include",
    "store",
    "stream",
    "prompt_cache_key",
    "prompt_cache_options",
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
    assert!(b.get("instructions").is_none());
    // The system prompt and the mid-conversation system message are developer messages.
    let dev: Vec<&Value> = input(&b)
        .iter()
        .filter(|i| i["role"] == "developer")
        .collect();
    assert_eq!(
        dev,
        [
            &system_item("You are LOW."),
            &json!({"type": "message", "role": "developer", "content": "Plan mode is on."})
        ]
    );
}

#[test]
fn empty_system_prompt_sends_no_instructions() {
    let b = build_body(
        &ChatRequest::simple("m", vec![Message::user_text("hi")]),
        &BodyOptions::default(),
    );
    assert!(b.get("instructions").is_none());
    assert!(!input(&b).iter().any(|i| i["role"] == "developer"), "{b}");
}

/// The developer message the system prompt `text` opens `input` with.
fn system_item(text: &str) -> Value {
    json!({"type": "message", "role": "developer",
        "content": [{"type": "input_text", "text": text}]})
}

#[test]
fn the_system_prompt_is_the_first_input_item_and_only_there() {
    // OpenAI's prompt-caching guide: from GPT-6.2 top-level `instructions` come after
    // `input` and are billed uncached even on a hit, so the prompt opens `input` instead.
    let b = body();
    assert!(b.get("instructions").is_none(), "{b}");
    assert_eq!(input(&b)[0], system_item("You are LOW."));
    assert_eq!(b.to_string().matches("You are LOW.").count(), 1, "{b}");

    // Its bytes are the same on every request of the epoch: with or without breakpoints,
    // as the history grows, after an effort change and whatever the tail's lifetime.
    let first = serde_json::to_string(&input(&b)[0]).unwrap();
    let mut longer_tail = full_request();
    longer_tail.cache.tail_ttl = low_types::CacheTtl::Long;
    for b in [
        build_body(&full_request(), &plain()),
        build_body(&next_turn(), &BodyOptions::default()),
        build_body(&next_turn(), &plain()),
        build_body(&with_effort_change("gpt-6.2-sol"), &BodyOptions::default()),
        build_body(&longer_tail, &BodyOptions::default()),
    ] {
        assert_eq!(serde_json::to_string(&input(&b)[0]).unwrap(), first, "{b}");
        assert!(b.get("instructions").is_none());
    }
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

/// The plain item forms, without explicit breakpoints (a model before GPT-5.6, or the
/// route refused them).
fn plain() -> BodyOptions {
    BodyOptions {
        cache_breakpoints: false,
        ..Default::default()
    }
}

#[test]
fn history_becomes_input_items() {
    let b = build_body(&full_request(), &plain());
    let items = input(&b);
    assert_eq!(items[0], system_item("You are LOW."));
    assert_eq!(items[1], json!({"role": "user", "content": "Read a.rs"}));
    // This adapter's reasoning goes back as it came; the Anthropic blocks do not.
    assert_eq!(
        items[2],
        json!({"type": "reasoning", "summary": [{"type": "summary_text", "text": "Look first."}],
            "encrypted_content": "gAAAA-enc"})
    );
    assert_eq!(
        items[3],
        json!({"role": "assistant", "content": "Reading."})
    );
    assert_eq!(
        items[4],
        json!({"type": "function_call", "call_id": "call_1", "name": "read",
            "arguments": "{\"path\":\"a.rs\"}"})
    );
    assert_eq!(
        items[5],
        json!({"type": "function_call", "call_id": "call_2", "name": "grep",
            "arguments": "{\"path\":\"b.rs\"}"})
    );
    assert_eq!(
        items[6],
        json!({"type": "function_call_output", "call_id": "call_1", "output": "fn main() {}"})
    );
    assert_eq!(
        items[7],
        json!({"type": "function_call_output", "call_id": "call_2",
            "output": "Error: no such file"})
    );
    // The result's image follows the outputs as a user item.
    assert_eq!(
        items[8],
        json!({"role": "user", "content": [{"type": "input_image",
            "image_url": "data:image/png;base64,iVBOR", "detail": "auto"}]})
    );
    assert_eq!(items[9]["role"], "developer");
    assert_eq!(
        items[10],
        json!({"role": "user", "content": [
            {"type": "input_text", "text": "What is this?"},
            {"type": "input_image", "image_url": "data:image/jpeg;base64,/9j/", "detail": "auto"}]})
    );
    assert_eq!(items.len(), 11);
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

/// `v` without its cache breakpoints: what the route renders.
fn unmarked(v: &Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| k.as_str() != "prompt_cache_breakpoint")
                .map(|(k, x)| (k.clone(), unmarked(x)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(unmarked).collect()),
        x => x.clone(),
    }
}

#[test]
fn consecutive_turns_share_a_byte_identical_prefix() {
    for opts in [BodyOptions::default(), plain()] {
        let one = unmarked(&build_body(&full_request(), &opts));
        let two = unmarked(&build_body(&next_turn(), &opts));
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
}

/// Each item's breakpoint lifetime, by index: `None` for an unmarked item.
fn marks(b: &Value) -> Vec<Option<String>> {
    input(b)
        .iter()
        .map(|i| {
            let parts = i
                .get("output")
                .or_else(|| i.get("content"))
                .and_then(Value::as_array)?;
            let marked: Vec<&Value> = parts
                .iter()
                .filter_map(|p| p.get("prompt_cache_breakpoint"))
                .collect();
            assert!(marked.len() <= 1, "one marker per item: {i}");
            let m = marked.first()?;
            assert_eq!(m["mode"], "explicit");
            assert_eq!(
                parts.last().unwrap().get("prompt_cache_breakpoint"),
                Some(*m),
                "on the item's last part"
            );
            Some(m["ttl"].as_str().unwrap().to_string())
        })
        .collect()
}

#[test]
fn explicit_breakpoints_mark_the_opening_and_the_newest_two_turns() {
    let b = body();
    assert_eq!(
        b["prompt_cache_options"],
        json!({"mode": "explicit", "ttl": "30m"})
    );
    let m = marks(&b);
    let at: Vec<(usize, &str)> = m
        .iter()
        .enumerate()
        .filter_map(|(i, t)| Some((i, t.as_deref()?)))
        .collect();
    // The opening user message for 12 hours (D9's stable prefix, closing the system
    // prompt's developer item before it, which takes none), and with the tail's 30
    // minutes the last item and the newest item of an earlier message (the tool result's
    // image, where the previous request put its own).
    assert_eq!(at, [(1, "12h"), (8, "30m"), (10, "30m")], "{b}");
    assert_eq!(input(&b)[0], system_item("You are LOW."));
    assert!(at.len() <= low_providers::responses::MAX_BREAKPOINTS);
    // Items that can take a breakpoint use the content-array form, marked or not.
    let items = input(&b);
    assert_eq!(
        items[6]["output"],
        json!([{"type": "input_text", "text": "fn main() {}"}])
    );
    assert_eq!(
        items[1]["content"],
        json!([{"type": "input_text", "text": "Read a.rs",
            "prompt_cache_breakpoint": {"mode": "explicit", "ttl": "12h"}}])
    );

    // The next turn moves the tail's two: to the new tool output (the last request's
    // place is now the earlier message's newest item) and the new user message.
    let two = build_body(&next_turn(), &BodyOptions::default());
    let m2 = marks(&two);
    let at2: Vec<usize> = (0..m2.len()).filter(|i| m2[*i].is_some()).collect();
    let last = input(&two).len() - 1;
    assert_eq!(at2, [1, last - 1, last], "{two}");
    assert_eq!(input(&two)[last - 1]["call_id"], "call_3");

    // The lifetimes follow `[cache]`.
    let mut r = full_request();
    r.cache.stable_ttl = low_types::CacheTtl::Short;
    r.cache.tail_ttl = low_types::CacheTtl::Long;
    let b = build_body(&r, &BodyOptions::default());
    assert_eq!(b["prompt_cache_options"]["ttl"], "12h");
    assert_eq!(marks(&b)[1].as_deref(), Some("30m"));
    assert_eq!(marks(&b)[10].as_deref(), Some("12h"));
}

#[test]
fn breakpoints_are_left_out_when_refused_or_before_gpt_5_6() {
    // Refused: implicit mode, string forms, no marker.
    let b = build_body(&full_request(), &plain());
    assert_eq!(
        b["prompt_cache_options"],
        json!({"mode": "implicit", "ttl": "30m"})
    );
    assert!(!b.to_string().contains("prompt_cache_breakpoint"));
    assert_eq!(input(&b)[1]["content"], "Read a.rs");
    // The options refused too: neither.
    let b = build_body(
        &full_request(),
        &BodyOptions {
            cache_options: false,
            ..Default::default()
        },
    );
    assert!(b.get("prompt_cache_options").is_none());
    assert!(!b.to_string().contains("prompt_cache_breakpoint"));
    // Models without explicit caching get neither.
    for model in ["gpt-5.5", "o4-mini", "m"] {
        let mut r = full_request();
        r.model = model.into();
        let b = build_body(&r, &BodyOptions::default());
        assert!(b.get("prompt_cache_options").is_none(), "{model}");
        assert!(
            !b.to_string().contains("prompt_cache_breakpoint"),
            "{model}"
        );
    }
    use low_providers::responses::{configuration_updates, explicit_cache, gpt_version};
    assert_eq!(gpt_version("gpt-6.2-sol"), Some((6, 2)));
    assert_eq!(gpt_version("gpt-6-luna"), Some((6, 0)));
    assert_eq!(gpt_version("gpt-5.6-terra"), Some((5, 6)));
    assert!(explicit_cache("gpt-5.6-luna") && !explicit_cache("gpt-5.5"));
    assert!(configuration_updates("gpt-6-luna") && !configuration_updates("gpt-5.6-sol"));
}

/// [`full_request`] with an effort change appended after its last user message.
fn with_effort_change(model: &str) -> ChatRequest {
    let mut r = full_request();
    r.model = model.into();
    let mut msgs = r.messages.to_vec();
    msgs.push(Message::control(low_types::Control::Effort {
        level: ReasoningLevel::Low,
    }));
    r.messages = Arc::from(msgs);
    r
}

#[test]
fn an_effort_change_is_a_configuration_update_on_gpt_6() {
    let b = build_body(&with_effort_change("gpt-6.2-sol"), &BodyOptions::default());
    let items = input(&b);
    assert_eq!(
        items.last().unwrap(),
        &json!({"type": "configuration_update", "reasoning": {"effort": "low"}})
    );
    // The epoch's effort stays at the top, so the cached prefix does too.
    assert_eq!(b["reasoning"]["effort"], "medium");
    let before = build_body(&full_request(), &BodyOptions::default());
    let rest = |b: &Value| {
        let mut b = unmarked(b);
        b.as_object_mut().unwrap().remove("input");
        b
    };
    assert_eq!(rest(&b), rest(&before));

    // Refused, or a model without it: no item, and the change replaces the top level.
    for (model, opts) in [
        (
            "gpt-6.2-sol",
            BodyOptions {
                configuration_update: false,
                ..Default::default()
            },
        ),
        ("gpt-5.6-sol", BodyOptions::default()),
    ] {
        let b = build_body(&with_effort_change(model), &opts);
        assert!(
            !b.to_string().contains("configuration_update"),
            "{model}: {b}"
        );
        assert_eq!(b["reasoning"]["effort"], "low", "{model}");
        assert!(
            !input(&b)
                .iter()
                .any(|i| i["role"] == "developer" && i["content"] == ""),
            "no empty developer message"
        );
    }
}

/// [`full_request`] on `model` at `level`.
fn at_level(model: &str, level: Option<ReasoningLevel>) -> ChatRequest {
    let mut r = full_request();
    r.model = model.into();
    r.reasoning.level = level;
    r
}

#[test]
fn a_model_gets_the_efforts_its_plan_entry_lists() {
    use ReasoningLevel::*;
    let sent = |level, efforts| {
        let opts = BodyOptions {
            efforts,
            ..Default::default()
        };
        build_body(&at_level("gpt-6.2-sol", Some(level)), &opts)
    };
    let effort = |b: &Value| b["reasoning"]["effort"].as_str().map(str::to_string);

    // Unknown: low, medium and high, higher clamped to high, and no off.
    assert_eq!(effort(&sent(XHigh, None)).as_deref(), Some("high"));
    assert_eq!(effort(&sent(Max, None)).as_deref(), Some("high"));
    assert!(sent(Off, None).get("reasoning").is_none());

    // Listed: what it takes as it is, `off` as `none` without a summary.
    let wide = Some(Efforts::of([Off, Low, Medium, High, XHigh]));
    assert_eq!(effort(&sent(XHigh, wide)).as_deref(), Some("xhigh"));
    assert_eq!(effort(&sent(Max, wide)).as_deref(), Some("xhigh"));
    let none = sent(Off, wide);
    assert_eq!(none["reasoning"], json!({"effort": "none"}));
    let max = Some(Efforts::of([Medium, High, Max]));
    assert_eq!(effort(&sent(Max, max)).as_deref(), Some("max"));
    assert_eq!(effort(&sent(XHigh, max)).as_deref(), Some("high"));
    // Below its lowest: its lowest. `off` it does not take: no reasoning settings.
    assert_eq!(effort(&sent(Low, max)).as_deref(), Some("medium"));
    assert!(sent(Off, max).get("reasoning").is_none());
}

#[test]
fn an_effort_change_item_sends_a_level_the_model_takes() {
    use ReasoningLevel::*;
    let opts = BodyOptions {
        efforts: Some(Efforts::of([Medium, High])),
        ..Default::default()
    };
    let b = build_body(&with_effort_change("gpt-6.2-sol"), &opts);
    assert_eq!(
        input(&b).last().unwrap(),
        &json!({"type": "configuration_update", "reasoning": {"effort": "medium"}})
    );
}
