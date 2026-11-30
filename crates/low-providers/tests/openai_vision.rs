//! Images on the OpenAI-compatible route: what each server says it takes in its model
//! list, and a tool result's images sent where the server takes them.

use low_providers::ChatRequest;
use low_providers::openai_chat::{Dialect, build_body, openai_vision, parse_models};
use low_types::{ContentBlock, Message, ResultPart, Role};
use serde_json::json;

#[test]
fn each_server_says_which_models_take_images() {
    let list = json!({"data": [
        {"id": "qwen-vl", "context_length": 32768,
         "architecture": {"input_modalities": ["text", "image"]}},
        {"id": "text-only", "architecture": {"input_modalities": ["text"]}},
        {"id": "bare"},
    ]});
    let or = parse_models(&list, Dialect::OpenRouter, None);
    let vision: Vec<bool> = or.iter().map(|m| m.caps.vision).collect();
    assert_eq!(vision, [true, false, false]);
    assert_eq!(or[0].context_window, 32768);
    assert!(or.iter().all(|m| !m.caps.web_search));

    let one = json!({"data": [{"id": "local"}]});
    let props = json!({"default_generation_settings": {"n_ctx": 65536},
        "modalities": {"vision": true}});
    let llama = parse_models(&one, Dialect::LlamaServer, Some(&props));
    assert!(llama[0].caps.vision);
    assert_eq!(llama[0].context_window, 65536);
    let old = parse_models(&one, Dialect::LlamaServer, Some(&json!({})));
    assert!(
        !old[0].caps.vision,
        "a build without `modalities` takes none"
    );

    for (id, yes) in [
        ("gpt-4o", true),
        ("gpt-4.1-mini", true),
        ("gpt-6.2-sol", true),
        ("o3", true),
        ("o4-mini", true),
        ("gpt-4o-audio-preview", false),
        ("gpt-4o-mini-transcribe", false),
        ("text-embedding-3-large", false),
        ("gpt-image-1", false),
        ("gpt-3.5-turbo", false),
        ("gpt-4", false),
    ] {
        assert_eq!(openai_vision(id), yes, "{id}");
    }
    let oa = parse_models(
        &json!({"data": [{"id": "gpt-6-luna"}]}),
        Dialect::OpenAi,
        None,
    );
    assert!(oa[0].caps.vision);
}

fn with_result_image() -> ChatRequest {
    ChatRequest::simple(
        "gpt-6.2-sol",
        vec![
            Message::user_text("Look at the chart."),
            Message::new(
                Role::Assistant,
                vec![ContentBlock::ToolUse {
                    id: "call_1".into(),
                    name: "read".into(),
                    input: json!({"path": "chart.png"}),
                    raw: None,
                }],
            ),
            Message::new(
                Role::User,
                vec![ContentBlock::ToolResult {
                    tool_use_id: "call_1".into(),
                    content: vec![
                        ResultPart::text("chart.png, 2 KB"),
                        ResultPart::Image {
                            media_type: "image/png".into(),
                            data: "iVBOR".into(),
                        },
                    ],
                    is_error: false,
                }],
            ),
            Message::new(
                Role::User,
                vec![
                    ContentBlock::Image {
                        media_type: "image/jpeg".into(),
                        data: "/9j/".into(),
                    },
                    ContentBlock::Text {
                        text: "And this photo.".into(),
                    },
                ],
            ),
        ],
    )
}

#[test]
fn images_go_as_image_url_parts_and_a_result_s_follow_its_tool_message() {
    let b = build_body(&with_result_image(), Dialect::OpenAi);
    let m = b["messages"].as_array().unwrap();
    assert_eq!(m[2]["role"], "tool");
    assert_eq!(m[2]["content"], "chart.png, 2 KB");
    assert_eq!(
        m[3],
        json!({"role": "user", "content": [{"type": "image_url",
            "image_url": {"url": "data:image/png;base64,iVBOR"}}]})
    );
    assert_eq!(
        m[4],
        json!({"role": "user", "content": [
            {"type": "text", "text": "And this photo."},
            {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,/9j/"}}]})
    );
    // A local server gets the result's text alone, as before.
    let local = build_body(&with_result_image(), Dialect::LlamaServer);
    let m = local["messages"].as_array().unwrap();
    assert_eq!(m.len(), 4);
    assert_eq!(m[2]["role"], "tool");
    assert_eq!(
        m[3]["content"][1]["type"], "image_url",
        "the user's own image"
    );
}
