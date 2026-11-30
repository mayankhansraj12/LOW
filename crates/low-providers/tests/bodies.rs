//! Body determinism for every request builder (plan-frontier 3.4): a scripted session of
//! five requests (tool calls, parallel calls, a reminder, an effort change), built with
//! `anthropic::build_body`, `responses::build_body` and `openai_chat::build_body` (OpenAI
//! and OpenRouter dialects).
//!
//! - The same request gives the same bytes, however it was assembled.
//! - Request n, cache markers removed, opens request n+1: the same top level, and its
//!   messages an item-for-item prefix. The one exception is a provider with no control
//!   item, where the effort change is made in place at the top (a deliberate miss).
//! - The last body of each builder is a fixture in `tests/fixtures/bodies/`, so any change
//!   to what goes on the wire is reviewed. `LOW_BLESS=1` rewrites them.

use low_providers::ChatRequest;
use low_providers::openai_chat::Dialect;
use low_providers::{anthropic, openai_chat, responses};
use low_types::{
    ContentBlock, Control, Message, ProviderKind, ReasoningLevel, ResultPart, Role, ToolSpec,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

fn tool(name: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: format!("The {name} tool."),
        input_schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
    }
}

/// An assistant step's reasoning, as `origin`'s adapter keeps it.
fn reasoning(origin: ProviderKind, n: u32) -> ContentBlock {
    match origin {
        ProviderKind::OpenAiResponses => ContentBlock::Opaque {
            origin,
            raw:
                json!({"type": "reasoning", "summary": [], "encrypted_content": format!("enc-{n}")})
                    .to_string(),
        },
        _ => ContentBlock::Thinking {
            text: format!("Step {n}: look first."),
            signature: Some(format!("sig-{n}")),
            origin,
        },
    }
}

fn call(id: &str, name: &str, path: &str) -> ContentBlock {
    ContentBlock::ToolUse {
        id: id.into(),
        name: name.into(),
        input: json!({"path": path}),
        raw: Some(format!("{{\"path\":\"{path}\"}}")),
    }
}

fn result(id: &str, text: &str) -> ContentBlock {
    ContentBlock::ToolResult {
        tool_use_id: id.into(),
        content: vec![ResultPart::text(text)],
        is_error: false,
    }
}

/// The session's five requests for `model`, whose reasoning has `origin`.
fn session(model: &str, origin: ProviderKind) -> Vec<ChatRequest> {
    let steps: Vec<Vec<Message>> = vec![
        vec![Message::user_text("Read a.rs and fix the parser.")],
        vec![
            Message::new(
                Role::Assistant,
                vec![reasoning(origin, 1), call("call_1", "read", "a.rs")],
            ),
            Message::new(Role::User, vec![result("call_1", "fn parse() {}")]),
        ],
        vec![
            Message::new(
                Role::Assistant,
                vec![
                    reasoning(origin, 2),
                    call("call_2", "read", "b.rs"),
                    call("call_3", "grep", "src"),
                ],
            ),
            Message::new(
                Role::User,
                vec![
                    result("call_2", "struct B;"),
                    result("call_3", "src/a.rs:1"),
                ],
            ),
        ],
        vec![
            Message::new(
                Role::Assistant,
                vec![ContentBlock::Text {
                    text: "Fixed.".into(),
                }],
            ),
            Message::user_text(
                "Now the tests.\n\n<system-reminder>\nThe permission mode is now `accept-edits`.\n</system-reminder>",
            ),
            Message::control(Control::Effort {
                level: ReasoningLevel::Low,
            }),
        ],
        vec![
            Message::new(
                Role::Assistant,
                vec![reasoning(origin, 3), call("call_4", "bash", "cargo test")],
            ),
            Message::new(Role::User, vec![result("call_4", "test result: ok")]),
        ],
    ];
    let mut out = Vec::new();
    let mut msgs: Vec<Message> = Vec::new();
    for step in steps {
        msgs.extend(step);
        let mut r = ChatRequest::simple(model, msgs.clone());
        r.set_system(
            "You are LOW, a coding agent.",
            "Environment: working directory /work; date 2026-11-29.",
        );
        r.tools = Arc::from(vec![tool("bash"), tool("grep"), tool("read")]);
        r.reasoning.level = Some(ReasoningLevel::High);
        r.echo_reasoning = true;
        r.cache_key = Some(low_providers::cache_key("20261129-1200-abcdef"));
        out.push(r);
    }
    out
}

/// One builder: its name, the session it is fed, how it builds a body, and which key holds
/// the conversation.
struct Builder {
    name: &'static str,
    requests: Vec<ChatRequest>,
    build: fn(&ChatRequest) -> Value,
    messages: &'static str,
    /// Top-level keys an effort change rewrites in place (no control item).
    effort_keys: &'static [&'static str],
}

fn builders() -> Vec<Builder> {
    vec![
        Builder {
            name: "anthropic",
            requests: session("claude-opus-5-5", ProviderKind::Anthropic),
            build: |r| anthropic::build_body(r, true),
            messages: "messages",
            effort_keys: &[],
        },
        Builder {
            name: "responses",
            requests: session("gpt-6.2-sol", ProviderKind::OpenAiResponses),
            build: |r| responses::build_body(r, &responses::BodyOptions::default()),
            messages: "input",
            effort_keys: &[],
        },
        Builder {
            name: "openai_chat",
            requests: session("gpt-6.2-sol", ProviderKind::OpenAi),
            build: |r| openai_chat::build_body(r, Dialect::OpenAi),
            messages: "messages",
            effort_keys: &["reasoning_effort"],
        },
        Builder {
            name: "openrouter",
            requests: session("anthropic/claude-opus-5-5", ProviderKind::OpenAiCompat),
            build: |r| openai_chat::build_body(r, Dialect::OpenRouter),
            messages: "messages",
            effort_keys: &["reasoning"],
        },
    ]
}

/// `v` without the markers that move between requests (OpenAI's breakpoints).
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
fn the_same_request_gives_the_same_bytes() {
    for b in builders() {
        for r in &b.requests {
            let one = serde_json::to_string(&(b.build)(r)).unwrap();
            // Assembled again from scratch: new allocations, the same state.
            let mut again = r.clone();
            again.messages = Arc::from(r.messages.to_vec());
            again.tools = Arc::from(r.tools.to_vec());
            let [a, c] = r.system_parts.clone();
            again.set_system(a.to_string(), c.to_string());
            let two = serde_json::to_string(&(b.build)(&again)).unwrap();
            assert_eq!(one, two, "{}", b.name);
        }
    }
}

#[test]
fn each_request_opens_the_next() {
    for b in builders() {
        let bodies: Vec<Value> = b.requests.iter().map(|r| unmarked(&(b.build)(r))).collect();
        for (n, pair) in bodies.windows(2).enumerate() {
            let (one, two) = (&pair[0], &pair[1]);
            let changed = b.requests[n + 1]
                .messages
                .iter()
                .skip(b.requests[n].messages.len())
                .any(|m| m.is_control());
            let rest = |v: &Value| {
                let mut v = v.as_object().unwrap().clone();
                v.remove(b.messages);
                if changed {
                    for k in b.effort_keys {
                        v.remove(*k);
                    }
                }
                Value::Object(v)
            };
            assert_eq!(rest(one), rest(two), "{}: request {n} to {}", b.name, n + 1);
            let a = one[b.messages].as_array().unwrap();
            let c = two[b.messages].as_array().unwrap();
            assert!(c.len() > a.len(), "{}: request {n} grows", b.name);
            for (i, (x, y)) in a.iter().zip(c).enumerate() {
                assert_eq!(x, y, "{}: request {n}, item {i}", b.name);
            }
        }
    }
}

#[test]
fn only_chat_completions_change_the_effort_in_place() {
    for b in builders() {
        let before = (b.build)(&b.requests[2]);
        let after = (b.build)(&b.requests[3]);
        let keys: Vec<&str> = b
            .effort_keys
            .iter()
            .copied()
            .filter(|k| before.get(*k) != after.get(*k))
            .collect();
        match b.name {
            // A control item; the top level stays.
            "anthropic" => {
                assert_eq!(after["output_config"], json!({"effort": "high"}));
                assert!(
                    after
                        .to_string()
                        .contains(r#""output_config":{"effort":"low"}"#)
                );
            }
            "responses" => {
                assert_eq!(after["reasoning"]["effort"], "high");
                assert!(after.to_string().contains("configuration_update"));
            }
            // Chat Completions cannot combine tools with reasoning on OpenAI: nothing sent.
            "openai_chat" => assert!(after.get("reasoning_effort").is_none()),
            "openrouter" => {
                assert_eq!(keys, ["reasoning"]);
                assert_eq!(after["reasoning"], json!({"effort": "low"}));
            }
            other => panic!("{other}"),
        }
        // No control message reaches a Chat Completions server in any form.
        if b.messages == "messages" && b.name != "anthropic" {
            for m in after["messages"].as_array().unwrap() {
                assert!(
                    !(m["role"] == "system" && m["content"] == ""),
                    "{}: an empty system message",
                    b.name
                );
            }
            let systems = after["messages"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|m| m["role"] == "system")
                .count();
            assert_eq!(systems, 1, "{}: only the system prompt", b.name);
        }
    }
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/bodies")
        .join(format!("{name}.json"))
}

#[test]
fn the_last_body_of_each_builder_is_its_fixture() {
    let bless = std::env::var_os("LOW_BLESS").is_some();
    for b in builders() {
        let body = (b.build)(b.requests.last().unwrap());
        let text = format!("{}\n", serde_json::to_string_pretty(&body).unwrap());
        let path = fixture(b.name);
        if bless {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &text).unwrap();
            continue;
        }
        let want = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{}: {e} (run with LOW_BLESS=1)", path.display()));
        assert_eq!(
            text,
            want,
            "{} differs from {} (LOW_BLESS=1 rewrites it)",
            b.name,
            path.display()
        );
    }
}

/// The web search blocks an assistant step brought back, as `origin`'s adapter keeps them.
fn searched(origin: ProviderKind) -> Vec<ContentBlock> {
    let raw = |v: Value| ContentBlock::Opaque {
        origin,
        raw: v.to_string(),
    };
    match origin {
        ProviderKind::Anthropic => vec![
            raw(
                json!({"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search",
                "input": {"query": "rust parser crates"}}),
            ),
            raw(
                json!({"type": "web_search_tool_result", "tool_use_id": "srvtoolu_1",
                "content": [{"type": "web_search_result", "url": "https://example.com/a",
                    "title": "A", "encrypted_content": "enc-a", "page_age": null}]}),
            ),
            ContentBlock::Text {
                text: "The usual choices are nom and winnow.".into(),
            },
        ],
        _ => vec![
            raw(
                json!({"type": "web_search_call", "id": "ws_1", "status": "completed",
                "action": {"type": "search", "query": "rust parser crates"}}),
            ),
            ContentBlock::Text {
                text: "The usual choices are nom and winnow.".into(),
            },
        ],
    }
}

/// [`session`] with web search offered, and a step that used it.
fn searching(model: &str, origin: ProviderKind) -> Vec<ChatRequest> {
    let mut out = session(model, origin);
    let mut next = out.last().unwrap().clone();
    let mut msgs = next.messages.to_vec();
    msgs.push(Message::new(Role::Assistant, searched(origin)));
    msgs.push(Message::user_text("Use winnow."));
    next.messages = Arc::from(msgs);
    out.push(next);
    for r in &mut out {
        r.server_tools = Arc::from([low_providers::ServerTool::WebSearch { max_uses: Some(5) }]);
    }
    out
}

#[test]
fn web_search_sits_after_lows_tools_and_its_blocks_replay_unchanged() {
    type Build = fn(&ChatRequest) -> Value;
    let cases: [(&str, ProviderKind, Build, &str); 2] = [
        (
            "claude-opus-5-5",
            ProviderKind::Anthropic,
            |r| anthropic::build_body(r, true),
            "messages",
        ),
        (
            "gpt-6.2-sol",
            ProviderKind::OpenAiResponses,
            |r| responses::build_body(r, &responses::BodyOptions::default()),
            "input",
        ),
    ];
    for (model, origin, build, key) in cases {
        let reqs = searching(model, origin);
        let bodies: Vec<Value> = reqs.iter().map(|r| unmarked(&build(r))).collect();
        for b in &bodies {
            let tools = b["tools"].as_array().unwrap();
            let last = tools.last().unwrap();
            match origin {
                ProviderKind::Anthropic => {
                    assert_eq!(
                        *last,
                        json!({"type": "web_search_20260209", "name": "web_search", "max_uses": 5})
                    );
                    assert_eq!(tools.len(), 4, "LOW's three tools, then the search");
                    assert!(
                        !b.to_string().contains("code_execution"),
                        "never declared beside it"
                    );
                }
                _ => {
                    assert_eq!(*last, json!({"type": "web_search"}));
                    assert_eq!(tools[0]["type"], "namespace");
                }
            }
        }
        // Each request opens the next, the effort change aside (a control item here).
        for pair in bodies.windows(2) {
            let rest = |v: &Value| {
                let mut v = v.as_object().unwrap().clone();
                v.remove(key);
                v
            };
            assert_eq!(rest(&pair[0]), rest(&pair[1]), "{model}");
            let (a, c) = (
                pair[0][key].as_array().unwrap(),
                pair[1][key].as_array().unwrap(),
            );
            assert_eq!(a[..], c[..a.len()], "{model}");
        }
        // The search blocks go back exactly as they came.
        let last = bodies.last().unwrap().to_string();
        for b in searched(origin) {
            if let ContentBlock::Opaque { raw, .. } = b {
                assert!(last.contains(&raw), "{model}: {raw} replayed unchanged");
            }
        }
    }
}

#[test]
fn without_web_search_the_tools_are_as_before() {
    for b in builders() {
        let body = (b.build)(b.requests.last().unwrap());
        assert!(
            !body.to_string().contains("web_search"),
            "{}: no search offered",
            b.name
        );
    }
    // The basic version on a model without dynamic filtering.
    let mut r = session("claude-haiku-5-5", ProviderKind::Anthropic).remove(0);
    r.server_tools = Arc::from([low_providers::ServerTool::WebSearch { max_uses: None }]);
    let body = anthropic::build_body(&r, false);
    assert_eq!(
        *body["tools"].as_array().unwrap().last().unwrap(),
        json!({"type": "web_search_20250305", "name": "web_search"})
    );
}
