//! Scripted provider for engine and agent-loop tests.

use crate::{
    CacheKind, CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
};
use async_trait::async_trait;
use low_types::{
    BlockKind, Capabilities, ContentBlock, InputLimits, ModelInfo, ProviderKind, Route, StopReason,
    StreamEvent, Timings, Usage,
};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// One scripted model reply.
#[derive(Clone, Debug)]
pub struct MockReply {
    pub blocks: Vec<ContentBlock>,
    pub stop: StopReason,
}

impl MockReply {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            blocks: vec![ContentBlock::Text { text: text.into() }],
            stop: StopReason::EndTurn,
        }
    }

    pub fn tool(id: &str, name: &str, input: serde_json::Value) -> Self {
        Self {
            blocks: vec![ContentBlock::ToolUse {
                id: id.into(),
                name: name.into(),
                raw: Some(input.to_string()),
                input,
            }],
            stop: StopReason::ToolUse,
        }
    }

    pub fn with_thinking(mut self, text: impl Into<String>) -> Self {
        self.blocks.insert(
            0,
            ContentBlock::Thinking {
                text: text.into(),
                signature: None,
                origin: ProviderKind::Mock,
            },
        );
        self
    }
}

pub struct MockProvider {
    id: String,
    script: Mutex<VecDeque<MockReply>>,
    /// Replies for one kind of request ([`MockProvider::push_for`]): the needle its first
    /// user message contains, and the reply, in the order pushed.
    keyed: Mutex<Vec<(String, MockReply)>>,
    /// Every request received, for assertions.
    pub requests: Arc<Mutex<Vec<ChatRequest>>>,
    pub context_window: u32,
    pub cache: CacheKind,
    /// What the next requests report, in order, instead of the rough count.
    usage: Mutex<VecDeque<Usage>>,
    /// The model reads images, and PDFs (plan-attachments 6.1). Neither by default.
    pub vision: bool,
    pub pdf: bool,
    /// What it takes of attached files, when not the default of [`MockProvider::input_limits`].
    pub inputs: Option<InputLimits>,
    /// The effort levels its model takes ([`Provider::efforts`]); `None`: not said.
    pub efforts: Option<Vec<low_types::ReasoningLevel>>,
}

impl MockProvider {
    pub fn new(replies: impl IntoIterator<Item = MockReply>) -> Self {
        Self {
            id: "mock".into(),
            script: Mutex::new(replies.into_iter().collect()),
            keyed: Mutex::new(Vec::new()),
            requests: Arc::new(Mutex::new(Vec::new())),
            context_window: 32_768,
            cache: CacheKind::LocalKv,
            usage: Mutex::new(VecDeque::new()),
            vision: false,
            pdf: false,
            inputs: None,
            efforts: None,
        }
    }

    /// A model that reads images and PDFs, with Claude's limits for an unknown model.
    pub fn with_files(mut self) -> Self {
        self.vision = true;
        self.pdf = true;
        self
    }

    /// What the model takes of attached files: exactly `limits`.
    pub fn with_inputs(mut self, limits: InputLimits) -> Self {
        self.inputs = Some(limits);
        self
    }

    /// Its model takes these effort levels, as a provider's model list would say.
    pub fn with_efforts(
        mut self,
        levels: impl IntoIterator<Item = low_types::ReasoningLevel>,
    ) -> Self {
        self.efforts = Some(levels.into_iter().collect());
        self
    }

    pub fn push(&self, reply: MockReply) {
        self.script.lock().unwrap().push_back(reply);
    }

    /// A reply taken only by a request whose first user message contains `needle` (a
    /// sub-agent's prompt, say), so requests that run at once each get their own. Replies
    /// for one needle go in the order pushed; a request that matches no needle with a reply
    /// left takes the plain queue.
    pub fn push_for(&self, needle: impl Into<String>, reply: MockReply) {
        self.keyed.lock().unwrap().push((needle.into(), reply));
    }

    /// The next reply for `req`: the first keyed one whose needle its first user message
    /// contains, else the plain queue's.
    fn next_reply(&self, req: &ChatRequest) -> Option<MockReply> {
        let first = req
            .messages
            .iter()
            .find(|m| m.role == low_types::Role::User)
            .map(|m| m.text())
            .unwrap_or_default();
        let mut keyed = self.keyed.lock().unwrap();
        if let Some(at) = keyed.iter().position(|(n, _)| first.contains(n.as_str())) {
            return Some(keyed.remove(at).1);
        }
        drop(keyed);
        self.script.lock().unwrap().pop_front()
    }

    /// Make the next request without a scripted usage report `usage` (cache writes, say)
    /// instead of the rough count of its bytes.
    pub fn push_usage(&self, usage: Usage) {
        self.usage.lock().unwrap().push_back(usage);
    }

    /// [`MockProvider::push_usage`] for each of `usage`, in order.
    pub fn with_usage(self, usage: impl IntoIterator<Item = Usage>) -> Self {
        self.usage.lock().unwrap().extend(usage);
        self
    }

    pub fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

fn rough_tokens(req: &ChatRequest) -> u64 {
    let bytes = req.system.len()
        + req
            .messages
            .iter()
            .map(|m| serde_json::to_string(m).map(|s| s.len()).unwrap_or(0))
            .sum::<usize>();
    (bytes / 4) as u64
}

#[async_trait]
impl Provider for MockProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::Mock
    }

    fn efforts(&self, _model: &str) -> Option<Vec<low_types::ReasoningLevel>> {
        self.efforts.clone()
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let mut m = ModelInfo::simple("mock-model", self.context_window);
        m.caps.vision = self.vision;
        m.caps.pdf = self.pdf;
        Ok(vec![m])
    }

    /// [`MockProvider::inputs`] when set; else Claude's limits for a model it does not know
    /// (1,568 px, 100 pages), with `vision` and `pdf` from `caps` when given, else from the
    /// mock's own flags.
    fn input_limits(&self, model: &str, caps: Option<&Capabilities>) -> InputLimits {
        if let Some(l) = &self.inputs {
            return l.clone();
        }
        let mut l = crate::anthropic::input_limits("claude-mock", None);
        let _ = model;
        l.route = Route::Other;
        l.vision = caps.map_or(self.vision, |c| c.vision);
        l.pdf = caps.map_or(self.pdf, |c| c.pdf);
        l
    }

    async fn stream(
        &self,
        req: ChatRequest,
        _cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let prompt = rough_tokens(&req);
        // Like Claude: notes where the request asks for them and the model writes them.
        let notes = req.thinking_display == low_types::ThinkingDisplay::Notes
            && crate::anthropic::writes_updates(&req.model);
        let reply = self.next_reply(&req);
        self.requests.lock().unwrap().push(req);
        let reply = reply.ok_or_else(|| ProviderError::Other("mock script exhausted".into()))?;
        let scripted = self.usage.lock().unwrap().pop_front();
        let mut events = vec![StreamEvent::Started {
            model: "mock-model".into(),
            notes,
        }];
        let mut out_tokens = 0u64;
        let searches = low_types::search::web_searches(&reply.blocks);
        for (i, b) in reply.blocks.iter().enumerate() {
            let index = i as u32;
            match b {
                ContentBlock::Text { text } => {
                    events.push(StreamEvent::BlockStart {
                        index,
                        kind: BlockKind::Text,
                    });
                    events.push(StreamEvent::TextDelta {
                        index,
                        text: text.clone(),
                    });
                    out_tokens += (text.len() / 4) as u64 + 1;
                }
                ContentBlock::Thinking { text, .. } => {
                    events.push(StreamEvent::BlockStart {
                        index,
                        kind: BlockKind::Thinking,
                    });
                    events.push(StreamEvent::ThinkingDelta {
                        index,
                        text: text.clone(),
                    });
                    out_tokens += (text.len() / 4) as u64 + 1;
                }
                ContentBlock::ToolUse {
                    id,
                    name,
                    raw,
                    input,
                } => {
                    events.push(StreamEvent::BlockStart {
                        index,
                        kind: BlockKind::ToolUse {
                            id: id.clone(),
                            name: name.clone(),
                        },
                    });
                    let json = raw.clone().unwrap_or_else(|| input.to_string());
                    out_tokens += (json.len() / 4) as u64 + 1;
                    events.push(StreamEvent::ToolInputDelta { index, json });
                }
                // A provider's web search, at the block it starts at: told running, then
                // done, as the real adapters tell it.
                ContentBlock::Opaque { .. } => {
                    for (_, search) in searches.iter().filter(|(at, _)| *at == i) {
                        let call = |phase| {
                            StreamEvent::HostedTool(low_types::HostedCall {
                                index,
                                phase,
                                search: search.clone(),
                            })
                        };
                        events.push(call(low_types::HostedPhase::Running));
                        events.push(call(match search.failed() {
                            true => low_types::HostedPhase::Failed,
                            false => low_types::HostedPhase::Done,
                        }));
                    }
                }
                _ => {}
            }
            events.push(StreamEvent::BlockStop {
                index,
                block: b.clone(),
            });
        }
        let usage = scripted.unwrap_or(Usage {
            input: prompt,
            output: out_tokens,
            ..Default::default()
        });
        let (prompt_n, predicted_n) = (usage.prompt_total() as u32, usage.output as u32);
        events.push(StreamEvent::Finished {
            stop: reply.stop,
            usage,
            timings: Some(Timings {
                prompt_n,
                prompt_ms: 10.0,
                predicted_n,
                predicted_ms: 10.0,
                cache_n: 0,
                ttft_ms: Some(10.0),
            }),
            notes: Vec::new(),
        });
        Ok(Box::pin(futures_util::stream::iter(
            events.into_iter().map(Ok),
        )))
    }

    fn cache_profile(&self) -> CacheProfile {
        CacheProfile {
            kind: self.cache,
            read_tps: 1000.0,
            strict_history: false,
            recurrent: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::Message;

    #[tokio::test]
    async fn replays_script_and_records_requests() {
        let p = MockProvider::new([MockReply::text("hi").with_thinking("hmm")]);
        let s = p
            .stream(
                ChatRequest::simple("m", vec![Message::user_text("x")]),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        let (msg, stop, _, _) = crate::collect(s).await.unwrap();
        assert_eq!(msg.text(), "hi");
        assert_eq!(msg.thinking(), "hmm");
        assert_eq!(stop, StopReason::EndTurn);
        assert_eq!(p.request_count(), 1);
    }

    async fn reply_to(p: &MockProvider, messages: Vec<Message>) -> String {
        let s = p
            .stream(ChatRequest::simple("m", messages), CancellationToken::new())
            .await
            .unwrap();
        crate::collect(s).await.unwrap().0.text()
    }

    #[tokio::test]
    async fn keyed_replies_go_to_the_request_whose_first_user_message_names_them() {
        let p = MockProvider::new([MockReply::text("plain 1"), MockReply::text("plain 2")]);
        p.push_for("Check the lexer", MockReply::text("lexer 1"));
        p.push_for("Find the parser", MockReply::text("parser 1"));
        p.push_for("Check the lexer", MockReply::text("lexer 2"));
        let task = |t: &str| {
            vec![
                Message::user_text(format!("{t} and report.")),
                Message::assistant_text("…"),
            ]
        };

        assert_eq!(reply_to(&p, task("Find the parser")).await, "parser 1");
        assert_eq!(reply_to(&p, task("Check the lexer")).await, "lexer 1");
        // The parent: no needle in its first user message, though a later one has one.
        let parent = vec![
            Message::user_text("Look into the build"),
            Message::user_text("Check the lexer"),
        ];
        assert_eq!(reply_to(&p, parent).await, "plain 1");
        assert_eq!(reply_to(&p, task("Check the lexer")).await, "lexer 2");
        // A needle with no reply left takes the plain queue.
        assert_eq!(reply_to(&p, task("Find the parser")).await, "plain 2");
        let s = p
            .stream(
                ChatRequest::simple("m", task("x")),
                CancellationToken::new(),
            )
            .await;
        assert!(s.is_err(), "exhausted");
        assert_eq!(p.request_count(), 6, "every request is recorded");
    }
}
