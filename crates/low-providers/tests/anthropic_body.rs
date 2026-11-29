//! The Messages API body: the two cached system blocks and their lifetimes, the thinking
//! display, effort changes as control messages, and the beta headers each needs. Also
//! how a response under `display: "updates"` carries the progress notes.

use low_providers::ChatRequest;
use low_providers::anthropic::{
    AnthropicStream, BodyOptions, DISPLAY_BETA, FALLBACK_BETA, MESSAGE_EFFORT_BETA, betas,
    build_body, build_body_with, per_message_effort, writes_updates,
};
use low_types::{
    CacheTtl, ContentBlock, Control, Message, ReasoningLevel, ResultPart, Role, StreamEvent,
    ThinkingDisplay,
};
use serde_json::{Value, json};
use std::sync::Arc;

fn request(model: &str) -> ChatRequest {
    let mut r = ChatRequest::simple(
        model,
        vec![
            Message::user_text("Read a.rs"),
            Message::new(
                Role::Assistant,
                vec![ContentBlock::ToolUse {
                    id: "toolu_1".into(),
                    name: "read".into(),
                    input: json!({"path": "a.rs"}),
                    raw: None,
                }],
            ),
            Message::new(
                Role::User,
                vec![ContentBlock::ToolResult {
                    tool_use_id: "toolu_1".into(),
                    content: vec![ResultPart::text("fn main() {}")],
                    is_error: false,
                }],
            ),
        ],
    );
    r.set_system("You are LOW.", "Working in /p on 2026-11-29.");
    r.reasoning.level = Some(ReasoningLevel::High);
    r
}

fn with_effort_change(model: &str) -> ChatRequest {
    let mut r = request(model);
    let mut msgs = r.messages.to_vec();
    msgs.push(Message::user_text("Now quickly."));
    msgs.push(Message::control(Control::Effort {
        level: ReasoningLevel::Low,
    }));
    r.messages = Arc::from(msgs);
    r
}

#[test]
fn the_system_prompt_is_two_blocks_with_bp1_and_bp2() {
    let b = build_body(&request("claude-opus-5-5"), false);
    assert_eq!(
        b["system"],
        json!([
            {"type": "text", "text": "You are LOW.",
                "cache_control": {"type": "ephemeral", "ttl": "1h"}},
            {"type": "text", "text": "Working in /p on 2026-11-29.",
                "cache_control": {"type": "ephemeral", "ttl": "1h"}},
        ])
    );
    // BP3, the tail: the top-level automatic breakpoint, five minutes (D9).
    assert_eq!(b["cache_control"], json!({"type": "ephemeral"}));
    // Three breakpoints of the four allowed.
    let n = b.to_string().matches("cache_control").count();
    assert_eq!(n, 3);
}

#[test]
fn an_empty_block_b_joins_block_a_and_a_bare_system_is_block_a() {
    let mut r = request("claude-opus-5-5");
    r.set_system("You are LOW.", "");
    let b = build_body(&r, false);
    assert_eq!(b["system"].as_array().unwrap().len(), 1);
    r.system = Arc::from("Only this.");
    let b = build_body(&r, false);
    assert_eq!(b["system"][0]["text"], "Only this.");
    assert_eq!(b["system"].as_array().unwrap().len(), 1);
    r.set_system("", "");
    assert!(build_body(&r, false).get("system").is_none());
}

#[test]
fn the_lifetimes_follow_the_cache_plan_and_a_long_entry_comes_first() {
    let mut r = request("claude-opus-5-5");
    r.cache.stable_ttl = CacheTtl::Short;
    let b = build_body(&r, false);
    assert_eq!(
        b["system"][0]["cache_control"],
        json!({"type": "ephemeral"})
    );
    assert_eq!(b["cache_control"], json!({"type": "ephemeral"}));
    // A one-hour tail behind a five-minute prefix is not allowed: the prefix is lifted.
    r.cache.tail_ttl = CacheTtl::Long;
    let b = build_body(&r, false);
    let long = json!({"type": "ephemeral", "ttl": "1h"});
    assert_eq!(b["system"][0]["cache_control"], long);
    assert_eq!(b["system"][1]["cache_control"], long);
    assert_eq!(b["cache_control"], long);
}

#[test]
fn the_display_follows_the_setting_and_the_model() {
    let display = |model: &str, d: ThinkingDisplay, opts: BodyOptions| {
        let mut r = request(model);
        r.thinking_display = d;
        let b = build_body_with(&r, false, &opts);
        assert_eq!(b["thinking"]["type"], "adaptive");
        let word = b["thinking"]["display"].as_str().unwrap().to_string();
        (word, betas(&r, false, &opts).contains(&DISPLAY_BETA))
    };
    let on = BodyOptions::default();
    for model in ["claude-opus-5-5", "claude-sonnet-5-5", "claude-fable-5-2"] {
        assert_eq!(
            display(model, ThinkingDisplay::Notes, on),
            ("updates".into(), true)
        );
    }
    // A model that writes no progress notes shows its reasoning as before (D8).
    assert_eq!(
        display("claude-haiku-5-5", ThinkingDisplay::Notes, on),
        ("summarized".into(), false)
    );
    assert_eq!(
        display("claude-opus-5-5", ThinkingDisplay::Summaries, on),
        ("summarized".into(), false)
    );
    assert_eq!(
        display("claude-opus-5-5", ThinkingDisplay::Off, on),
        ("omitted".into(), false)
    );
    // Once refused for the model: summaries.
    let refused = BodyOptions {
        updates: false,
        ..on
    };
    assert_eq!(
        display("claude-opus-5-5", ThinkingDisplay::Notes, refused),
        ("summarized".into(), false)
    );
}

#[test]
fn an_effort_change_is_a_system_message_on_the_models_that_take_it() {
    let r = with_effort_change("claude-opus-5-5");
    let b = build_body(&r, false);
    let msgs = b["messages"].as_array().unwrap();
    assert_eq!(
        msgs.last().unwrap(),
        &json!({"role": "system", "content": [], "output_config": {"effort": "low"}})
    );
    // The epoch's effort stays at the top, so the cached prefix does too.
    assert_eq!(b["output_config"], json!({"effort": "high"}));
    assert_eq!(
        betas(&r, false, &BodyOptions::default()),
        [DISPLAY_BETA, MESSAGE_EFFORT_BETA]
    );
    // Everything before the change is the request without it.
    let plain = build_body(&request("claude-opus-5-5"), false);
    let before = &plain["messages"].as_array().unwrap()[..];
    assert_eq!(&msgs[..before.len()], before);
    // No beta without a change.
    assert!(
        !betas(&request("claude-opus-5-5"), true, &BodyOptions::default())
            .contains(&MESSAGE_EFFORT_BETA)
    );
}

#[test]
fn elsewhere_an_effort_change_replaces_the_top_level_effort() {
    let refused = BodyOptions {
        message_effort: false,
        ..Default::default()
    };
    for (model, opts) in [
        ("claude-fable-5", BodyOptions::default()),
        ("claude-sonnet-5", BodyOptions::default()),
        ("claude-opus-5-5", refused),
    ] {
        let r = with_effort_change(model);
        let b = build_body_with(&r, false, &opts);
        assert_eq!(b["output_config"], json!({"effort": "low"}), "{model}");
        let msgs = b["messages"].as_array().unwrap();
        assert!(
            msgs.iter().all(|m| m["role"] != "system"),
            "{model}: no control message"
        );
        assert!(
            !b.to_string().contains("(empty)"),
            "{model}: not an empty user turn"
        );
        assert!(!betas(&r, false, &opts).contains(&MESSAGE_EFFORT_BETA));
    }
}

#[test]
fn model_lists_take_dated_ids_but_not_neighbours() {
    assert!(writes_updates("claude-opus-5-5-20261001"));
    assert!(!writes_updates("claude-opus-5"));
    assert!(!writes_updates("claude-haiku-5-5"));
    assert!(per_message_effort("claude-opus-5"));
    assert!(per_message_effort("claude-haiku-5-5"));
    assert!(!per_message_effort("claude-fable-5"));
    assert!(!per_message_effort("claude-sonnet-5"));
    assert!(!per_message_effort("claude-opus-5-x"));
}

#[test]
fn the_fallback_beta_is_listed_first() {
    let r = request("claude-opus-5-5");
    assert_eq!(
        betas(&r, true, &BodyOptions::default()),
        [FALLBACK_BETA, DISPLAY_BETA]
    );
    let b = build_body(&r, true);
    assert_eq!(b["fallbacks"], "default");
}

/// A response under `display: "updates"`, shaped as the migration guide describes it
/// (addition 3 of "Migrating to Claude Fable 5.1"): the reasoning block comes back with
/// an empty `thinking` and its signature; the progress update is its own `thinking`
/// block, streamed by `thinking_delta`, right before the `tool_use` it introduces. No
/// live recording exists yet (the lanes have no network); the lead's F2 gate run with a
/// real key confirms it.
fn updates_response() -> Vec<Value> {
    vec![
        json!({"type": "message_start", "message": {"model": "claude-opus-5-5",
            "usage": {"input_tokens": 12, "output_tokens": 1}}}),
        json!({"type": "content_block_start", "index": 0,
            "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
        json!({"type": "content_block_delta", "index": 0,
            "delta": {"type": "signature_delta", "signature": "EreasonSig"}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "content_block_start", "index": 1,
            "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
        json!({"type": "content_block_delta", "index": 1,
            "delta": {"type": "thinking_delta", "thinking": "Found the parser; reading its tests next."}}),
        json!({"type": "content_block_delta", "index": 1,
            "delta": {"type": "signature_delta", "signature": "EnoteSig"}}),
        json!({"type": "content_block_stop", "index": 1}),
        json!({"type": "content_block_start", "index": 2,
            "content_block": {"type": "tool_use", "id": "toolu_2", "name": "read", "input": {}}}),
        json!({"type": "content_block_delta", "index": 2,
            "delta": {"type": "input_json_delta", "partial_json": "{\"path\":\"t.rs\"}"}}),
        json!({"type": "content_block_stop", "index": 2}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"},
            "usage": {"output_tokens": 40}}),
    ]
}

#[test]
fn under_updates_the_note_is_the_non_empty_thinking_block() {
    let mut st = AnthropicStream::new("claude-opus-5-5");
    let mut out = Vec::new();
    for e in updates_response() {
        st.on_event(&e, &mut out).unwrap();
    }
    st.finish(&mut out);
    let blocks: Vec<&ContentBlock> = out
        .iter()
        .filter_map(|e| match e {
            StreamEvent::BlockStop { block, .. } => Some(block),
            _ => None,
        })
        .collect();
    // Reasoning: empty, kept with its signature to be sent back.
    assert!(
        matches!(blocks[0], ContentBlock::Thinking { text, signature: Some(s), .. }
        if text.is_empty() && s == "EreasonSig")
    );
    // The progress note: readable text in a thinking block, before the call.
    assert!(
        matches!(blocks[1], ContentBlock::Thinking { text, signature: Some(s), .. }
        if text == "Found the parser; reading its tests next." && s == "EnoteSig")
    );
    assert!(matches!(blocks[2], ContentBlock::ToolUse { .. }));
    // Its text streams as thinking deltas of its own block.
    assert!(out.iter().any(
        |e| matches!(e, StreamEvent::ThinkingDelta { index: 1, text }
        if text.starts_with("Found"))
    ));
    // Both go back unchanged in the next request.
    let mut r = request("claude-opus-5-5");
    let mut msgs = r.messages.to_vec();
    msgs.push(Message::new(
        Role::Assistant,
        blocks.into_iter().cloned().collect(),
    ));
    r.messages = Arc::from(msgs);
    let b = build_body(&r, false);
    let last = b["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        last["content"][0],
        json!({"type": "thinking", "thinking": "", "signature": "EreasonSig"})
    );
    assert_eq!(last["content"][1]["signature"], "EnoteSig");
}
