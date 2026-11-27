use serde::{Deserialize, Serialize};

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
}
