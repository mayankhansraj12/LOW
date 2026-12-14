use crate::ToolCallId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A tool as advertised to the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema for the input object.
    pub input_schema: serde_json::Value,
}

/// A tool invocation requested by the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: serde_json::Value,
}

/// What a tool can do; drives the permission defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    ReadOnly,
    Edit,
    Execute,
    Network,
    Meta,
    /// A tool from a Model Context Protocol server (`mcp__<server>__<tool>`).
    Mcp,
}

/// One-line description of a finished tool call for transcripts and status lines.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolSummary {
    pub ok: bool,
    /// e.g. `read src/lib.rs:1-150`
    pub title: String,
    /// e.g. `212 lines, 60 shown`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Tokens the result added to the context.
    pub tokens: u32,
    pub elapsed_ms: u64,
    /// Path of the spill file holding the full output, if it was capped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spilled: Option<String>,
    /// Allow everything let the call through where the default mode would have asked:
    /// its row says "allowed by mode", quietly (plan-frontier 3.1.3). Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allowed_by_mode: bool,
    /// The user's own `!command`, run as a `bash` call of theirs: a failure of it is the
    /// user's to see, so its card opens (the failure rule). Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_user: bool,
}

/// How one tool call went, kept with the answer that made it ([`crate::Shown::tools`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallSummary {
    pub call: ToolCallId,
    pub summary: ToolSummary,
    /// The call's label, as [`crate::Event::ToolStarted`] gave it, so a transcript rebuilt
    /// later labels the row as it was labelled live. Left out when there was none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// A `task` call: its sub-agent's final node, so a resumed session has its tree. Left
    /// out for every other call, and for a `task` call from before sub-agents had nodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::AgentNode>,
}

/// A tool call's title, as transcripts and status lines show it: `read src/lib.rs:1-150`,
/// `bash cargo test`, `todo (2 items)`. The engine titles each call it runs this way, and
/// frontends title a call rebuilt from a session log the same way. Arguments that came as a
/// string of JSON are read as the object it holds.
pub fn tool_title(name: &str, input: &Value) -> String {
    let parsed = match input {
        Value::String(s) => serde_json::from_str::<Value>(s)
            .ok()
            .filter(Value::is_object),
        _ => None,
    };
    let input = parsed.as_ref().unwrap_or(input);
    let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or("");
    match name {
        "read" => {
            let path = text("path");
            match (
                input.get("offset").and_then(Value::as_u64),
                input.get("limit").and_then(Value::as_u64),
            ) {
                (Some(o), Some(l)) => format!("read {path}:{o}-{}", o + l.saturating_sub(1)),
                (Some(o), None) => format!("read {path}:{o}-"),
                _ => format!("read {path}"),
            }
        }
        "write" | "edit" => format!("{name} {}", text("path")),
        "glob" | "grep" => format!("{name} {}", text("pattern")),
        "fetch" => format!("fetch {}", text("url")),
        "bash" => {
            let first: String = text("command")
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(80)
                .collect();
            format!("bash {first}")
        }
        "ask" => {
            let question: String = text("question").chars().take(60).collect();
            format!("ask {question}")
        }
        "todo" => {
            let n = input
                .get("todos")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            format!("todo ({n} items)")
        }
        "task" => {
            let description: String = text("description").chars().take(60).collect();
            format!("task {description}")
        }
        // A background command's id (plan-windows-shell 2.3).
        "bash_output" | "bash_kill" => {
            let id: String = text("id").chars().take(20).collect();
            format!("{name} {id}")
        }
        _ => match name
            .strip_prefix("mcp__")
            .and_then(|rest| rest.split_once("__"))
        {
            Some((server, tool)) => format!("mcp {server}:{tool}"),
            None => name.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn titles_name_what_a_call_works_on() {
        for (name, input, title) in [
            ("read", json!({"path": "src/lib.rs"}), "read src/lib.rs"),
            (
                "read",
                json!({"path": "src/lib.rs", "offset": 40, "limit": 13}),
                "read src/lib.rs:40-52",
            ),
            ("read", json!({"path": "a.rs", "offset": 7}), "read a.rs:7-"),
            ("edit", json!({"path": "src/parse.rs"}), "edit src/parse.rs"),
            (
                "write",
                json!({"path": "benches/x.rs"}),
                "write benches/x.rs",
            ),
            ("grep", json!({"pattern": "fn main"}), "grep fn main"),
            ("glob", json!({"pattern": "**/*.rs"}), "glob **/*.rs"),
            (
                "fetch",
                json!({"url": "https://docs.rs"}),
                "fetch https://docs.rs",
            ),
            (
                "bash",
                json!({"command": "cargo test\ncargo bench"}),
                "bash cargo test",
            ),
            (
                "todo",
                json!({"todos": [{"text": "a"}, {"text": "b"}]}),
                "todo (2 items)",
            ),
            ("todo", json!({}), "todo (0 items)"),
            ("ask", json!({"question": "All tests?"}), "ask All tests?"),
            ("exit_plan", json!({"plan": "…"}), "exit_plan"),
            ("frobnicate", json!({"path": "a"}), "frobnicate"),
            (
                "task",
                json!({"description": "Find the parser", "prompt": "…"}),
                "task Find the parser",
            ),
            (
                "mcp__tracker__create_issue",
                json!({"title": "x"}),
                "mcp tracker:create_issue",
            ),
            ("mcp__broken", json!({}), "mcp__broken"),
            (
                "bash_output",
                json!({"id": "b1", "wait_ms": 500}),
                "bash_output b1",
            ),
            ("bash_kill", json!({"id": "b2"}), "bash_kill b2"),
        ] {
            assert_eq!(tool_title(name, &input), title, "{name} {input}");
        }
        // Long commands and questions are cut; arguments sent as a string of JSON are read.
        let long = "x".repeat(100);
        assert_eq!(
            tool_title("bash", &json!({ "command": long })).len(),
            "bash ".len() + 80
        );
        assert_eq!(
            tool_title("ask", &json!({ "question": long })).len(),
            "ask ".len() + 60
        );
        assert_eq!(
            tool_title("task", &json!({ "description": long })).len(),
            "task ".len() + 60
        );
        assert_eq!(
            tool_title("read", &json!(r#"{"path": "a.rs"}"#)),
            "read a.rs"
        );
    }
}
