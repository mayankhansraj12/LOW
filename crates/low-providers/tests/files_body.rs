//! Attached files in request bodies (plan-attachments 2, 4.2, 5.2, 5.4).
//!
//! - Each builder renders [`ContentBlock::Media`] as section 2 shows it: Anthropic `image`
//!   and `document`; Responses `input_image` and `input_file`; Chat Completions `image_url`
//!   and `file`. llama-server takes images only.
//! - A user message with a file goes part by part in block order; one without renders as
//!   before (the goldens of `bodies.rs` stay byte for byte).
//! - BP4: Anthropic's fourth breakpoint on the newest message with a file, at the stable
//!   lifetime, never on the request's last message; OpenRouter's Claude models mirror it.
//! - Request n, cache markers removed, opens request n+1 with files in the history.
//! - What each route takes (`input_limits`), and the mock's flags.
//! - The last body of each builder is a fixture in `tests/fixtures/bodies/*_files.json`.
//!   `LOW_BLESS=1` rewrites them.

use low_providers::mock::MockProvider;
use low_providers::openai_chat::Dialect;
use low_providers::{ChatRequest, Provider, anthropic, openai_chat, responses};
use low_types::{
    CacheTtl, Capabilities, ContentBlock, ImageTokens, MediaDetail, Message, ResultPart, Role,
    Route,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

/// Standard base64 with padding (the tests have no base64 crate).
fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

const PDF: &[u8] = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< >>\n%%EOF\n";
const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
];

fn pdf(detail: Option<MediaDetail>) -> ContentBlock {
    ContentBlock::Media {
        media_type: "application/pdf".into(),
        data: b64(PDF),
        name: Some("report.pdf".into()),
        detail,
    }
}

fn png(detail: Option<MediaDetail>) -> ContentBlock {
    ContentBlock::Media {
        media_type: "image/png".into(),
        data: b64(PNG),
        name: Some("screenshot.png".into()),
        detail,
    }
}

fn text(t: &str) -> ContentBlock {
    ContentBlock::Text { text: t.into() }
}

const PDF_LABEL: &str = "[#6.f1] report.pdf (PDF, 12 pages)";
const PNG_LABEL: &str = "[#6.f2] screenshot.png (image, 1456 × 819)";
const QUESTION: &str = "What changed between these two?";

/// The user message of section 2 as the engine expands it for `route`: a label and the
/// file for each, then the typed text. llama-server gets the PDF's text.
fn files_message(route: Route) -> Message {
    let (pdf_detail, png_detail) = match route {
        Route::ChatgptPlan => (Some(MediaDetail::Low), Some(MediaDetail::High)),
        Route::OpenAi => (None, Some(MediaDetail::High)),
        _ => (None, None),
    };
    let first = if route == Route::LlamaServer {
        vec![
            text("[#6.f1] report.pdf (PDF, 12 pages, as text: pictures are left out)"),
            text("<file>\n--- page 1 ---\nThe parser.\n</file>"),
        ]
    } else {
        vec![text(PDF_LABEL), pdf(pdf_detail)]
    };
    let mut content = first;
    content.extend([text(PNG_LABEL), png(png_detail), text(QUESTION)]);
    Message::new(Role::User, content)
}

fn tool(name: &str) -> low_types::ToolSpec {
    low_types::ToolSpec {
        name: name.into(),
        description: format!("The {name} tool."),
        input_schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
    }
}

/// A session with files in its first and third user turns, and a tool call between: five
/// requests.
fn session(model: &str, route: Route) -> Vec<ChatRequest> {
    let call = ContentBlock::ToolUse {
        id: "call_1".into(),
        name: "read".into(),
        input: json!({"path": "src/parse.rs"}),
        raw: Some("{\"path\":\"src/parse.rs\"}".into()),
    };
    let result = ContentBlock::ToolResult {
        tool_use_id: "call_1".into(),
        content: vec![ResultPart::text("fn parse() {}")],
        is_error: false,
    };
    let more = Message::new(
        Role::User,
        vec![
            text("[#8.f1] diagram.png (image, 800 × 600)"),
            png(match route {
                Route::ChatgptPlan | Route::OpenAi => Some(MediaDetail::High),
                _ => None,
            }),
            text("And this one?"),
        ],
    );
    let steps: Vec<Vec<Message>> = vec![
        vec![files_message(route)],
        vec![
            Message::new(Role::Assistant, vec![call]),
            Message::new(Role::User, vec![result]),
        ],
        vec![
            Message::new(Role::Assistant, vec![text("The parser moved.")]),
            more,
        ],
        vec![
            Message::new(Role::Assistant, vec![text("It shows the same parser.")]),
            Message::user_text("Thanks."),
        ],
    ];
    let mut out = Vec::new();
    let mut msgs: Vec<Message> = Vec::new();
    for step in steps {
        msgs.extend(step);
        let mut r = ChatRequest::simple(model, msgs.clone());
        r.set_system(
            "You are LOW, a coding agent.",
            "Environment: working directory /work; date 2026-11-30.",
        );
        r.tools = Arc::from(vec![tool("read")]);
        r.cache_key = Some(low_providers::cache_key("20261130-1200-abcdef"));
        out.push(r);
    }
    out
}

struct Builder {
    name: &'static str,
    requests: Vec<ChatRequest>,
    build: fn(&ChatRequest) -> Value,
    messages: &'static str,
}

/// The plan route's options: no explicit breakpoints, so the parts are as section 2 shows.
fn plan_opts() -> responses::BodyOptions {
    responses::BodyOptions {
        cache_options: false,
        cache_breakpoints: false,
        configuration_update: false,
        ..responses::BodyOptions::default()
    }
}

fn builders() -> Vec<Builder> {
    vec![
        Builder {
            name: "anthropic_files",
            requests: session("claude-opus-5-5", Route::Anthropic),
            build: |r| anthropic::build_body(r, false),
            messages: "messages",
        },
        Builder {
            name: "responses_files",
            requests: session("gpt-6.2-sol", Route::ChatgptPlan),
            build: |r| responses::build_body(r, &plan_opts()),
            messages: "input",
        },
        Builder {
            name: "openai_chat_files",
            requests: session("gpt-6.2-sol", Route::OpenAi),
            build: |r| openai_chat::build_body(r, Dialect::OpenAi),
            messages: "messages",
        },
        Builder {
            name: "openrouter_files",
            requests: session("anthropic/claude-opus-5-5", Route::Compatible),
            build: |r| openai_chat::build_body(r, Dialect::OpenRouter),
            messages: "messages",
        },
        Builder {
            name: "llama_files",
            requests: session("bonsai", Route::LlamaServer),
            build: |r| openai_chat::build_body(r, Dialect::LlamaServer),
            messages: "messages",
        },
    ]
}

/// `v` without the cache markers that move between requests (`cache_control` inside the
/// conversation, OpenAI's breakpoints). The top level's markers stay.
fn unmarked(v: &Value, depth: usize) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| {
                    k.as_str() != "prompt_cache_breakpoint"
                        && !(depth > 0 && k.as_str() == "cache_control")
                })
                .map(|(k, x)| (k.clone(), unmarked(x, depth + 1)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(|x| unmarked(x, depth + 1)).collect()),
        x => x.clone(),
    }
}

fn data_url(mt: &str, bytes: &[u8]) -> String {
    format!("data:{mt};base64,{}", b64(bytes))
}

#[test]
fn anthropic_sends_the_blocks_of_section_2() {
    let r = &session("claude-opus-5-5", Route::Anthropic)[0];
    let body = anthropic::build_body(r, false);
    assert_eq!(
        body["messages"][0],
        json!({"role": "user", "content": [
            {"type": "text", "text": PDF_LABEL},
            {"type": "document",
             "source": {"type": "base64", "media_type": "application/pdf", "data": b64(PDF)},
             "title": "report.pdf"},
            {"type": "text", "text": PNG_LABEL},
            {"type": "image",
             "source": {"type": "base64", "media_type": "image/png", "data": b64(PNG)}},
            {"type": "text", "text": QUESTION},
        ]}),
        "no BP4 on the request's last message: the tail's marker is there"
    );
    assert!(!body.to_string().contains("citations"));
}

/// Where `body`'s conversation carries `cache_control`: (message, block, marker).
fn markers(body: &Value, key: &str) -> Vec<(usize, usize, Value)> {
    let mut out = Vec::new();
    for (i, m) in body[key].as_array().unwrap().iter().enumerate() {
        if let Some(parts) = m["content"].as_array() {
            for (j, p) in parts.iter().enumerate() {
                if let Some(c) = p.get("cache_control") {
                    out.push((i, j, c.clone()));
                }
            }
        }
    }
    out
}

#[test]
fn bp4_marks_the_newest_message_with_a_file_at_the_stable_lifetime() {
    let reqs = session("claude-opus-5-5", Route::Anthropic);
    let long = json!({"type": "ephemeral", "ttl": "1h"});
    // Request 2: the files message is no longer last.
    let b = anthropic::build_body(&reqs[1], false);
    assert_eq!(markers(&b, "messages"), [(0, 4, long.clone())]);
    // Request 3 ends with the second file's message: the marker stays on the first.
    let b = anthropic::build_body(&reqs[2], false);
    assert_eq!(markers(&b, "messages"), [(0, 4, long.clone())]);
    // Request 4: it moves to the newest.
    let b = anthropic::build_body(&reqs[3], false);
    assert_eq!(markers(&b, "messages"), [(4, 2, long.clone())]);
    // Four breakpoints at most: BP1, BP2, BP4 and the tail's.
    assert_eq!(b.to_string().matches("cache_control").count(), 4);
    assert_eq!(b["cache_control"], json!({"type": "ephemeral"}));

    // A five-minute plan: the same lifetime as the tail.
    let mut r = reqs[3].clone();
    r.cache.stable_ttl = CacheTtl::Short;
    let b = anthropic::build_body(&r, false);
    assert_eq!(
        markers(&b, "messages"),
        [(4, 2, json!({"type": "ephemeral"}))]
    );

    // No file, no fourth marker.
    let plain = ChatRequest::simple(
        "claude-opus-5-5",
        vec![
            Message::user_text("hi"),
            Message::new(Role::Assistant, vec![text("hello")]),
            Message::user_text("again"),
        ],
    );
    assert!(markers(&anthropic::build_body(&plain, false), "messages").is_empty());
}

#[test]
fn openrouters_claude_models_mirror_bp4() {
    let reqs = session("anthropic/claude-opus-5-5", Route::Compatible);
    let long = json!({"type": "ephemeral", "ttl": "1h"});
    // messages[0] is the system message with BP1 and BP2.
    let b = openai_chat::build_body(&reqs[0], Dialect::OpenRouter);
    assert_eq!(markers(&b, "messages").len(), 2, "BP1 and BP2 only");
    let b = openai_chat::build_body(&reqs[3], Dialect::OpenRouter);
    let m = markers(&b, "messages");
    assert_eq!(m.len(), 3, "{m:?}");
    assert_eq!(m[2].2, long);
    assert_eq!(
        b["messages"][m[2].0]["content"][m[2].1]["text"],
        "And this one?"
    );
    // Other servers get no marker at all.
    for d in [Dialect::OpenAi, Dialect::LlamaServer, Dialect::Generic] {
        let b = openai_chat::build_body(&reqs[3], d);
        assert!(!b.to_string().contains("cache_control"), "{d:?}");
    }
}

#[test]
fn responses_sends_the_parts_of_section_2() {
    let r = &session("gpt-6.2-sol", Route::ChatgptPlan)[0];
    let body = responses::build_body(r, &plan_opts());
    assert_eq!(
        body["input"][1],
        json!({"role": "user", "content": [
            {"type": "input_text", "text": PDF_LABEL},
            {"type": "input_file", "filename": "report.pdf",
             "file_data": data_url("application/pdf", PDF), "detail": "low"},
            {"type": "input_text", "text": PNG_LABEL},
            {"type": "input_image", "image_url": data_url("image/png", PNG), "detail": "high"},
            {"type": "input_text", "text": QUESTION},
        ]})
    );
    // A model that refused `detail` on a file gets it on images only.
    let opts = responses::BodyOptions {
        file_detail: false,
        ..plan_opts()
    };
    let body = responses::build_body(r, &opts);
    let parts = &body["input"][1]["content"];
    assert!(parts[1].get("detail").is_none());
    assert_eq!(parts[3]["detail"], "high");
    // With explicit breakpoints the message is the epoch's first: marked on its last part.
    let body = responses::build_body(r, &responses::BodyOptions::default());
    assert!(
        body["input"][1]["content"][4]
            .get("prompt_cache_breakpoint")
            .is_some()
    );
}

#[test]
fn chat_completions_sends_the_parts_of_section_2() {
    let r = &session("gpt-6.2-sol", Route::OpenAi)[0];
    let body = openai_chat::build_body(r, Dialect::OpenAi);
    assert_eq!(
        body["messages"][1],
        json!({"role": "user", "content": [
            {"type": "text", "text": PDF_LABEL},
            {"type": "file", "file": {"filename": "report.pdf",
                                      "file_data": data_url("application/pdf", PDF)}},
            {"type": "text", "text": PNG_LABEL},
            {"type": "image_url",
             "image_url": {"url": data_url("image/png", PNG), "detail": "high"}},
            {"type": "text", "text": QUESTION},
        ]})
    );
}

/// TODO(R-A3): which form Chat Completions wants in `file.file_data` is not verified. The
/// reference calls it "the base64 encoded file data"; the Responses guide shows a data URL.
/// LOW sends the data URL (plan-attachments 2.2) until the first live request with an
/// OpenAI key says otherwise; the switch is one line in `openai_chat::media_part`.
#[test]
fn todo_r_a3_chat_completions_file_data_is_a_data_url() {
    let r = &session("gpt-6.2-sol", Route::OpenAi)[0];
    let body = openai_chat::build_body(r, Dialect::OpenAi);
    let data = body["messages"][1]["content"][1]["file"]["file_data"]
        .as_str()
        .unwrap();
    assert!(data.starts_with("data:application/pdf;base64,"), "{data}");
    assert!(
        body["messages"][1]["content"][1]["file"]
            .get("detail")
            .is_none(),
        "Chat Completions has no detail on a file"
    );
}

#[test]
fn llama_server_takes_images_and_never_a_file() {
    let r = &session("bonsai", Route::LlamaServer)[0];
    let body = openai_chat::build_body(r, Dialect::LlamaServer);
    let parts = body["messages"][1]["content"].as_array().unwrap();
    let kinds: Vec<&str> = parts.iter().map(|p| p["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["text", "text", "text", "image_url", "text"]);
    assert_eq!(
        parts[3],
        json!({"type": "image_url", "image_url": {"url": data_url("image/png", PNG)}}),
        "no detail where the engine set none"
    );
    // A PDF that reached it anyway is left out, not sent as a part it cannot read.
    let mut r = r.clone();
    r.messages = Arc::from(vec![Message::new(
        Role::User,
        vec![text(PDF_LABEL), pdf(None), text(QUESTION)],
    )]);
    let body = openai_chat::build_body(&r, Dialect::LlamaServer);
    assert!(!body.to_string().contains("\"file\""));
    assert_eq!(body["messages"][1]["content"].as_array().unwrap().len(), 2);
}

#[test]
fn a_message_without_a_file_renders_as_before() {
    // Texts joined, then the inline images: not part by part.
    let old = ContentBlock::Image {
        media_type: "image/png".into(),
        data: b64(PNG),
    };
    let r = ChatRequest::simple(
        "gpt-6.2-sol",
        vec![Message::new(
            Role::User,
            vec![text("one"), old.clone(), text("two")],
        )],
    );
    let b = openai_chat::build_body(&r, Dialect::OpenAi);
    let kinds: Vec<&str> = b["messages"][0]["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["text", "text", "image_url"]);
    let b = responses::build_body(&r, &plan_opts());
    let parts = b["input"][0]["content"].as_array().unwrap();
    assert_eq!(parts[2]["type"], "input_image");
    assert_eq!(parts[2]["detail"], "auto", "old images keep `auto`");
    // Beside a file, an old image keeps its place and its `auto`.
    let r = ChatRequest::simple(
        "gpt-6.2-sol",
        vec![Message::new(
            Role::User,
            vec![text("one"), old, pdf(None), text("two")],
        )],
    );
    let b = responses::build_body(&r, &plan_opts());
    let kinds: Vec<&str> = b["input"][0]["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["input_text", "input_image", "input_file", "input_text"]
    );
}

#[test]
fn each_request_opens_the_next_with_files_in_the_history() {
    for b in builders() {
        let bodies: Vec<Value> = b
            .requests
            .iter()
            .map(|r| unmarked(&(b.build)(r), 0))
            .collect();
        for (n, pair) in bodies.windows(2).enumerate() {
            let rest = |v: &Value| {
                let mut v = v.as_object().unwrap().clone();
                v.remove(b.messages);
                Value::Object(v)
            };
            assert_eq!(rest(&pair[0]), rest(&pair[1]), "{}: request {n}", b.name);
            let (x, y) = (
                pair[0][b.messages].as_array().unwrap(),
                pair[1][b.messages].as_array().unwrap(),
            );
            assert!(y.len() > x.len(), "{}: request {n} grows", b.name);
            assert_eq!(x[..], y[..x.len()], "{}: request {n}", b.name);
        }
        // The same request gives the same bytes, however it was assembled.
        for r in &b.requests {
            let mut again = r.clone();
            again.messages = Arc::from(r.messages.to_vec());
            assert_eq!(
                serde_json::to_string(&(b.build)(r)).unwrap(),
                serde_json::to_string(&(b.build)(&again)).unwrap(),
                "{}",
                b.name
            );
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

// ---------------------------------------------------------------------------------------
// What each route takes (plan-attachments 4.2).

#[test]
fn claude_reads_larger_images_from_4_7() {
    for (id, v, high) in [
        ("claude-opus-5-5", Some((5, 5)), true),
        ("claude-fable-5", Some((5, 0)), true),
        ("claude-opus-4-7", Some((4, 7)), true),
        ("claude-opus-4-6", Some((4, 6)), false),
        ("claude-haiku-4-5-20251001", Some((4, 5)), false),
        ("anthropic/claude-sonnet-5-5", Some((5, 5)), true),
        ("claude-3-5-sonnet-20241022", None, false),
    ] {
        assert_eq!(anthropic::claude_version(id), v, "{id}");
        assert_eq!(anthropic::high_res(id), high, "{id}");
    }
}

#[test]
fn anthropic_limits_follow_the_table() {
    let l = anthropic::input_limits("claude-opus-5-5", None);
    assert_eq!(l.route, Route::Anthropic);
    assert!(l.vision && l.pdf && !l.pdf_detail);
    assert_eq!(l.image_edge, 2_576);
    assert_eq!(
        l.image_tokens,
        ImageTokens::Patch {
            px: 28,
            max_tokens: 4_784,
            times_1000: 1_000
        }
    );
    assert_eq!((l.pdf_max_pages, l.max_images), (600, 600));
    assert_eq!(l.image_max_bytes, 5 * 1024 * 1024);
    assert_eq!(l.files_room, None);
    assert_eq!(l.image_types.len(), 4);
    // A model LOW does not know: 1,568 px at a 200K window.
    let l = anthropic::input_limits("claude-haiku-4-5", None);
    assert!(l.vision && l.pdf);
    assert_eq!(l.image_edge, 1_568);
    assert_eq!((l.pdf_max_pages, l.max_images), (100, 100));
    // The caller's capabilities (configuration overrides) win.
    let caps = Capabilities {
        vision: false,
        pdf: false,
        ..Capabilities::default()
    };
    let l = anthropic::input_limits("claude-opus-5-5", Some(&caps));
    assert!(!l.vision && !l.pdf);
    assert!(anthropic::models().iter().all(|m| m.caps.pdf));
    assert!(anthropic::model_info("claude-new-9").caps.pdf);
}

#[test]
fn openai_key_limits_follow_the_table() {
    let l = openai_chat::input_limits(Dialect::OpenAi, "gpt-6.2-sol", None);
    assert_eq!(l.route, Route::OpenAi);
    assert!(l.vision && l.pdf && !l.pdf_detail);
    assert_eq!(l.image_edge, 2_048);
    assert_eq!(
        l.image_tokens,
        ImageTokens::Patch {
            px: 32,
            max_tokens: 3_000,
            times_1000: 1_200
        }
    );
    assert_eq!(l.pdf_page_tokens, 3_000);
    for id in ["gpt-4o", "gpt-4.1-mini", "gpt-5", "gpt-5.1", "o3"] {
        let l = openai_chat::input_limits(Dialect::OpenAi, id, None);
        assert_eq!(
            l.image_tokens,
            ImageTokens::Tiles {
                base: 85,
                tile: 170
            },
            "{id}"
        );
        assert_eq!(l.pdf_page_tokens, 307, "{id}");
    }
    let l = openai_chat::input_limits(Dialect::OpenAi, "gpt-3.5-turbo", None);
    assert!(!l.vision && !l.pdf);
    // The model list says the same.
    let m = openai_chat::parse_models(
        &json!({"data": [{"id": "gpt-6-luna"}, {"id": "gpt-3.5-turbo"}]}),
        Dialect::OpenAi,
        None,
    );
    assert_eq!(
        m.iter().map(|m| m.caps.pdf).collect::<Vec<_>>(),
        [true, false]
    );
}

#[test]
fn other_servers_limits_follow_the_table() {
    let vision = Capabilities {
        vision: true,
        ..Capabilities::default()
    };
    let l = openai_chat::input_limits(Dialect::LlamaServer, "bonsai", Some(&vision));
    assert_eq!(l.route, Route::LlamaServer);
    assert!(l.vision && !l.pdf);
    assert_eq!(l.image_edge, 1_024);
    assert_eq!(l.image_max_bytes, 2 * 1024 * 1024);
    assert_eq!(l.image_tokens, ImageTokens::Flat { tokens: 1_024 });
    assert_eq!(l.image_types, ["image/png", "image/jpeg"]);
    assert!(!openai_chat::input_limits(Dialect::LlamaServer, "bonsai", None).vision);

    for d in [Dialect::OpenRouter, Dialect::Ollama, Dialect::Generic] {
        let l = openai_chat::input_limits(d, "some/model", Some(&vision));
        assert_eq!(l.route, Route::Compatible);
        assert!(l.vision && !l.pdf, "{d:?}");
        assert_eq!(l.image_edge, 1_568);
        assert_eq!(l.image_tokens, ImageTokens::Flat { tokens: 1_500 });
        // `[providers.<id>.models] pdf = true`, applied by the caller.
        let both = Capabilities {
            pdf: true,
            ..vision.clone()
        };
        assert!(openai_chat::input_limits(d, "some/model", Some(&both)).pdf);
    }
    // OpenRouter's model list gives no PDF flag: only the configuration does.
    let m = openai_chat::parse_models(
        &json!({"data": [{"id": "x", "architecture": {"input_modalities": ["text", "image", "file"]}}]}),
        Dialect::OpenRouter,
        None,
    );
    assert!(m[0].caps.vision && !m[0].caps.pdf);
}

#[test]
fn the_plan_route_has_a_byte_room() {
    struct NoToken;
    #[async_trait::async_trait]
    impl low_providers::auth::TokenSource for NoToken {
        async fn token(
            &self,
        ) -> Result<low_providers::http::Secret, low_providers::auth::AuthError> {
            Ok(low_providers::http::Secret::new("t"))
        }
        async fn rejected(
            &self,
            _: &low_providers::http::Secret,
        ) -> Result<low_providers::http::Secret, low_providers::auth::AuthError> {
            Ok(low_providers::http::Secret::new("t"))
        }
    }
    let p = responses::OpenAiResponses::plan_route(
        "chatgpt",
        "http://127.0.0.1:9/v1",
        Arc::new(NoToken),
    );
    let l = Provider::input_limits(&p, "gpt-6.2-sol", None);
    assert_eq!(l.route, Route::ChatgptPlan);
    assert!(l.vision && l.pdf && l.pdf_detail);
    assert_eq!(l.files_room, Some(786_432));
    assert_eq!(
        l.files_room,
        Some(responses::BODY_LIMIT - responses::TEXT_ROOM)
    );
    assert_eq!(l.image_edge, 1_568);
    assert_eq!(l.image_max_bytes, 250 * 1024);
    let text_only = Capabilities::default();
    let l = Provider::input_limits(&p, "gpt-6.2-sol", Some(&text_only));
    assert!(!l.vision && !l.pdf);
    // The model list's vision is its PDF flag.
    let m = responses::parse_models(&json!({"models": [
        {"slug": "a", "visibility": "list", "input_modalities": ["text", "image"]},
        {"slug": "b", "visibility": "list", "input_modalities": ["text"]},
    ]}));
    assert_eq!(
        m.iter().map(|m| m.caps.pdf).collect::<Vec<_>>(),
        [true, false]
    );
    // Off the plan route, no room is set.
    let p = responses::OpenAiResponses::new("x", "http://127.0.0.1:9/v1", Arc::new(NoToken));
    assert_eq!(
        Provider::input_limits(&p, "gpt-6.2-sol", None).files_room,
        None
    );
}

#[tokio::test]
async fn the_mock_has_flags_and_limits() {
    let m = MockProvider::new([]);
    assert!(!m.vision && !m.pdf);
    let l = m.input_limits("mock-model", None);
    assert!(!l.vision && !l.pdf);
    let m = MockProvider::new([]).with_files();
    let l = m.input_limits("mock-model", None);
    assert!(l.vision && l.pdf);
    assert_eq!((l.image_edge, l.pdf_max_pages), (1_568, 100));
    let listed = m.list_models().await.unwrap();
    assert!(listed[0].caps.vision && listed[0].caps.pdf);
    let mut own = low_types::InputLimits::text_only();
    own.files_room = Some(1_000);
    let m = MockProvider::new([]).with_inputs(own.clone());
    assert_eq!(m.input_limits("mock-model", None), own);
}
