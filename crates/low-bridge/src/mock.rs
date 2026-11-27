//! `low host --mock <file>`: a scripted model instead of a real one, for the app's
//! self-test and the Swift integration tests. Package R1 defines the file format and
//! installs it as the host's `TargetFactory`.

/// Scripted model replies, one per model request, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MockScript {
    pub replies: Vec<MockReply>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MockReply {
    /// A text answer (markdown), ending the turn.
    Text(String),
    /// A tool call; the next reply answers its result.
    Tool {
        name: String,
        input: serde_json::Value,
    },
}
