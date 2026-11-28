use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    System,
    User,
    Assistant,
}

/// Which provider family produced a block. Thinking and opaque blocks are replayed
/// byte-for-byte to the family that produced them and dropped for any other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// Generic OpenAI-compatible Chat Completions server.
    OpenAiCompat,
    /// llama.cpp `llama-server` (upstream or a fork).
    LlamaServer,
    /// Ollama's OpenAI-compatible endpoint.
    Ollama,
    /// Anthropic Messages API.
    Anthropic,
    /// OpenAI's own API.
    OpenAi,
    /// OpenAI's Responses API, used with a ChatGPT plan sign-in.
    OpenAiResponses,
    /// Scripted provider used in tests.
    Mock,
}

impl ProviderKind {
    pub fn is_local(self) -> bool {
        matches!(self, ProviderKind::LlamaServer | ProviderKind::Ollama)
    }

    /// Two kinds belong to the same "family" when their reasoning blocks are interchangeable.
    pub fn same_family(self, other: ProviderKind) -> bool {
        use ProviderKind::*;
        let fam = |k: ProviderKind| match k {
            OpenAiCompat | LlamaServer | Ollama => 0,
            Anthropic => 1,
            OpenAi => 2,
            Mock => 3,
            OpenAiResponses => 4,
        };
        fam(self) == fam(other)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentBlock>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    Thinking {
        text: String,
        /// Provider signature (Anthropic) that must be replayed unchanged.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signature: Option<String>,
        origin: ProviderKind,
    },
    ToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
        /// The arguments exactly as the model produced them. Replaying these bytes keeps the
        /// local KV cache valid (re-serialising can reorder keys or change spacing).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        raw: Option<String>,
    },
    ToolResult {
        tool_use_id: String,
        content: Vec<ResultPart>,
        #[serde(default)]
        is_error: bool,
    },
    Image {
        media_type: String,
        /// Base64 data.
        data: String,
    },
    /// A provider block LOW does not interpret (e.g. Anthropic `redacted_thinking`).
    Opaque {
        origin: ProviderKind,
        /// Exact JSON of the block.
        raw: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResultPart {
    Text { text: String },
    Image { media_type: String, data: String },
}

impl Message {
    pub fn new(role: Role, content: Vec<ContentBlock>) -> Self {
        Self { role, content }
    }

    pub fn user_text(text: impl Into<String>) -> Self {
        Self::new(Role::User, vec![ContentBlock::Text { text: text.into() }])
    }

    pub fn assistant_text(text: impl Into<String>) -> Self {
        Self::new(
            Role::Assistant,
            vec![ContentBlock::Text { text: text.into() }],
        )
    }

    /// Concatenated visible text of the message.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for b in &self.content {
            if let ContentBlock::Text { text } = b {
                out.push_str(text);
            }
        }
        out
    }

    /// Concatenated reasoning text of the message.
    pub fn thinking(&self) -> String {
        let mut out = String::new();
        for b in &self.content {
            if let ContentBlock::Thinking { text, .. } = b {
                out.push_str(text);
            }
        }
        out
    }

    pub fn tool_uses(&self) -> impl Iterator<Item = (&str, &str, &serde_json::Value)> {
        self.content.iter().filter_map(|b| match b {
            ContentBlock::ToolUse {
                id, name, input, ..
            } => Some((id.as_str(), name.as_str(), input)),
            _ => None,
        })
    }

    pub fn has_tool_uses(&self) -> bool {
        self.content
            .iter()
            .any(|b| matches!(b, ContentBlock::ToolUse { .. }))
    }
}

impl ResultPart {
    pub fn text(text: impl Into<String>) -> Self {
        ResultPart::Text { text: text.into() }
    }
}

/// Plain text of a tool result's parts (images are skipped).
pub fn result_text(parts: &[ResultPart]) -> String {
    let mut out = String::new();
    for p in parts {
        if let ResultPart::Text { text } = p {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(text);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_block_round_trips_with_type_tag() {
        let m = Message::new(
            Role::Assistant,
            vec![
                ContentBlock::Thinking {
                    text: "hmm".into(),
                    signature: None,
                    origin: ProviderKind::LlamaServer,
                },
                ContentBlock::ToolUse {
                    id: "call_1".into(),
                    name: "read".into(),
                    input: serde_json::json!({"path": "a.rs"}),
                    raw: Some("{\"path\":\"a.rs\"}".into()),
                },
            ],
        );
        let s = serde_json::to_string(&m).unwrap();
        assert!(s.contains("\"type\":\"thinking\""));
        assert!(s.contains("\"type\":\"tool_use\""));
        let back: Message = serde_json::from_str(&s).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn families() {
        assert!(ProviderKind::LlamaServer.same_family(ProviderKind::OpenAiCompat));
        assert!(!ProviderKind::Anthropic.same_family(ProviderKind::OpenAi));
    }
}
