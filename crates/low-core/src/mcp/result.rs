//! A `tools/call` result as the model and the transcript get it.
//!
//! - `text` blocks are the text, control characters other than newline and tab removed.
//! - Images, audio and embedded blobs are saved under the session's `spill/` and named in
//!   the text; they are not sent to the model (wave 5 decision O10).
//! - `resource_link` and embedded text resources become a line naming them, then the text.
//! - `structuredContent` is used, as compact JSON, only when no text block came.
//! - `isError` is an error result for the model; `input_required` (elicitation) is one
//!   too, since LOW does not ask the user for a server.

use super::jsonrpc::{ResultType, result_type};
use crate::tools::ToolOutput;
use base64::Engine;
use serde_json::Value;
use std::path::Path;

/// The text of a result for elicitation, which LOW does not do.
pub const INPUT_REQUIRED: &str =
    "The server asked for input from the user (elicitation), which LOW does not support.";

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

/// Save a base64 blob under `spill`, returning the line that names it.
fn save(spill: &Path, call_id: &str, n: usize, kind: &str, mime: &str, data: &str) -> String {
    let bytes = match base64::engine::general_purpose::STANDARD.decode(data.trim()) {
        Ok(b) => b,
        Err(_) => return format!("[{kind} {mime}: the data did not decode]"),
    };
    let ext = mime
        .split('/')
        .nth(1)
        .and_then(|s| s.split([';', '+']).next())
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or("bin");
    let safe_id: String = call_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let file = spill.join(format!("mcp-{safe_id}-{n}.{ext}"));
    let size = format!("{} KB", bytes.len().div_ceil(1024));
    match std::fs::create_dir_all(spill).and_then(|()| std::fs::write(&file, &bytes)) {
        Ok(()) => format!("[{kind} {mime}, {size}, saved to {}]", file.display()),
        Err(e) => format!("[{kind} {mime}, {size}, not saved: {e}]"),
    }
}

/// The tool output of a `tools/call` result.
pub fn output(result: &Value, spill: &Path, call_id: &str) -> ToolOutput {
    if result_type(result) == ResultType::InputRequired {
        return ToolOutput {
            text: INPUT_REQUIRED.into(),
            is_error: true,
            detail: Some("error".into()),
            ..Default::default()
        };
    }
    let mut parts: Vec<String> = Vec::new();
    let mut any_text = false;
    for (n, block) in result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let s = |k: &str| block.get(k).and_then(Value::as_str).unwrap_or_default();
        match s("type") {
            "text" => {
                any_text = true;
                parts.push(clean(s("text")));
            }
            kind @ ("image" | "audio") => {
                parts.push(save(spill, call_id, n, kind, s("mimeType"), s("data")))
            }
            "resource_link" => {
                let mut line = format!("[resource {} {}", s("name"), s("uri"));
                if !s("mimeType").is_empty() {
                    line.push_str(&format!(" ({})", s("mimeType")));
                }
                line.push(']');
                if !s("description").is_empty() {
                    line = format!(
                        "{}: {}]",
                        line.trim_end_matches(']'),
                        clean(s("description"))
                    );
                }
                parts.push(line);
            }
            "resource" => {
                let r = block.get("resource").cloned().unwrap_or_default();
                let rs = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or_default();
                if let Some(text) = r.get("text").and_then(Value::as_str) {
                    any_text = true;
                    parts.push(format!("[resource {}]\n{}", rs("uri"), clean(text)));
                } else if let Some(blob) = r.get("blob").and_then(Value::as_str) {
                    let mime = if rs("mimeType").is_empty() {
                        "application/octet-stream"
                    } else {
                        rs("mimeType")
                    };
                    parts.push(save(spill, call_id, n, "resource", mime, blob));
                } else {
                    parts.push(format!("[resource {}]", rs("uri")));
                }
            }
            other => parts.push(format!("[unsupported content type \"{}\"]", clean(other))),
        }
    }
    if !any_text && let Some(sc) = result.get("structuredContent") {
        parts.insert(0, serde_json::to_string(sc).unwrap_or_default());
    }
    let text = parts.join("\n");
    let is_error = result.get("isError").and_then(Value::as_bool) == Some(true);
    let detail = if is_error {
        "error".to_string()
    } else {
        let n = text.lines().count().max(usize::from(!text.is_empty()));
        format!("{n} line{}", if n == 1 { "" } else { "s" })
    };
    ToolOutput {
        text,
        is_error,
        detail: Some(detail),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A folder of the test's own: the tests run at once, and each removes its folder.
    fn dir(test: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("low-mcp-result-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn each_content_type_becomes_text() {
        let spill = dir("each_content_type_becomes_text");
        let png = base64::engine::general_purpose::STANDARD.encode([0x89u8, b'P', b'N', b'G']);
        let r = json!({"content":[
            {"type":"text","text":"Found 2\u{1b}[31m issues\n\tok"},
            {"type":"image","data":png,"mimeType":"image/png"},
            {"type":"audio","data":png,"mimeType":"audio/wav"},
            {"type":"resource_link","uri":"file:///p/main.rs","name":"main.rs","mimeType":"text/x-rust","description":"Entry point"},
            {"type":"resource","resource":{"uri":"file:///p/a.txt","text":"hello"}},
            {"type":"resource","resource":{"uri":"file:///p/b.bin","blob":png,"mimeType":"application/pdf"}},
            {"type":"video","data":"x"}
        ]});
        let out = output(&r, &spill, "call_1");
        let lines: Vec<&str> = out.text.lines().collect();
        assert_eq!(lines[0], "Found 2[31m issues");
        assert_eq!(lines[1], "\tok");
        assert!(
            lines[2].starts_with("[image image/png, 1 KB, saved to ")
                && lines[2].ends_with("mcp-call_1-1.png]"),
            "{}",
            lines[2]
        );
        assert!(lines[3].starts_with("[audio audio/wav, 1 KB, saved to "));
        assert_eq!(
            lines[4],
            "[resource main.rs file:///p/main.rs (text/x-rust): Entry point]"
        );
        assert_eq!(lines[5], "[resource file:///p/a.txt]");
        assert_eq!(lines[6], "hello");
        assert!(lines[7].starts_with("[resource application/pdf, 1 KB, saved to "));
        assert_eq!(lines[8], "[unsupported content type \"video\"]");
        assert!(!out.is_error);
        assert_eq!(out.detail.as_deref(), Some("9 lines"));
        assert_eq!(
            std::fs::read(spill.join("mcp-call_1-1.png")).unwrap(),
            [0x89, b'P', b'N', b'G']
        );
        let _ = std::fs::remove_dir_all(&spill);
    }

    #[test]
    fn errors_structured_content_and_input_required() {
        let spill = dir("errors_structured_content_and_input_required");
        let out = output(
            &json!({"content":[{"type":"text","text":"no such repo"}],"isError":true}),
            &spill,
            "c",
        );
        assert!(out.is_error);
        assert_eq!(out.text, "no such repo");
        assert_eq!(out.detail.as_deref(), Some("error"));
        let out = output(
            &json!({"content":[],"structuredContent":{"basket_id":"bsk_1"}}),
            &spill,
            "c",
        );
        assert_eq!(out.text, r#"{"basket_id":"bsk_1"}"#);
        // With a text block, the structured copy is not repeated.
        let out = output(
            &json!({"content":[{"type":"text","text":"{\"a\":1}"}],"structuredContent":{"a":1}}),
            &spill,
            "c",
        );
        assert_eq!(out.text, "{\"a\":1}");
        let out = output(&json!({"structuredContent":[1,2]}), &spill, "c");
        assert_eq!(out.text, "[1,2]");
        let out = output(
            &json!({"resultType":"input_required","inputRequests":{}}),
            &spill,
            "c",
        );
        assert!(out.is_error);
        assert_eq!(out.text, INPUT_REQUIRED);
    }
}
