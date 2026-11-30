use crate::ReasoningLevel;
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
    /// A control message ([`Message::control`]): a `system` message with no content that
    /// changes how the model goes on, appended so the cached prefix before it stays.
    /// Left out of every other message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<Control>,
}

/// What a control message changes from where it sits (plan-frontier 3.4.3). The engine
/// appends one as a transcript item of origin [`crate::Origin::Control`] instead of
/// changing the request's top level, which would make the provider read everything again.
///
/// Each provider renders it its own way, or drops it where it has no such item:
/// - Anthropic: `{"role": "system", "content": [], "output_config": {"effort": "low"}}`,
///   with the beta header `mid-conversation-output-config-2026-07-01`, on the models that
///   take per-message effort (Fable 5.2, Mythos 5.2, Fable 5.1, Mythos 5.1, Opus 5.5,
///   Opus 5, Sonnet 5.5, Haiku 5.5). Placed right after a user turn with new input it
///   applies to the reply to that turn; elsewhere, from the next such turn.
/// - OpenAI Responses: a `configuration_update` input item (GPT-6 and later).
/// - Others: nothing; the engine changes the top level there instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Control {
    /// The effort from here on. Never [`ReasoningLevel::Off`]: turning reasoning off is a
    /// change of the thinking configuration, made at the top level.
    Effort { level: ReasoningLevel },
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
    /// A file the user attached, by reference ([`crate::FileBlock`]). This is what the
    /// transcript and the log hold; providers never see it: the engine expands it into a
    /// label and a [`ContentBlock::Media`] or text block just before a request.
    File(crate::FileBlock),
    /// A file's bytes, in a request only: the engine makes these from `File` blocks. Never
    /// logged, never sent to a frontend. Providers render it by `media_type`: an image, or
    /// a PDF document.
    Media {
        media_type: String,
        /// Base64 data.
        data: String,
        /// The file's name, where the provider takes one (a PDF's `filename`, `title`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// OpenAI's `detail`; `None` leaves it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<crate::MediaDetail>,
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
        Self {
            role,
            content,
            control: None,
        }
    }

    /// A control message: role `system`, no content.
    pub fn control(control: Control) -> Self {
        Self {
            role: Role::System,
            content: Vec::new(),
            control: Some(control),
        }
    }

    /// A control message, which only some providers render.
    pub fn is_control(&self) -> bool {
        self.control.is_some()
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
    fn a_control_message_round_trips_and_others_leave_it_out() {
        let m = Message::control(Control::Effort {
            level: ReasoningLevel::Low,
        });
        let s = serde_json::to_string(&m).unwrap();
        assert_eq!(
            s,
            r#"{"role":"system","content":[],"control":{"type":"effort","level":"low"}}"#
        );
        assert_eq!(serde_json::from_str::<Message>(&s).unwrap(), m);
        assert!(m.is_control());
        let plain = serde_json::to_string(&Message::user_text("hi")).unwrap();
        assert!(!plain.contains("control"), "{plain}");
    }

    #[test]
    fn families() {
        assert!(ProviderKind::LlamaServer.same_family(ProviderKind::OpenAiCompat));
        assert!(!ProviderKind::Anthropic.same_family(ProviderKind::OpenAi));
    }
}
