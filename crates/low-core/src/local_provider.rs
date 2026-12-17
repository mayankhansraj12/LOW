//! The provider of a `local/<id>` session: it asks the local models hub
//! ([`crate::local_hub`]) for the model's server before each request, so a session opens
//! without starting one, and talks to that server as an OpenAI-compatible one.
//!
//! The load runs in the hub, so a request given up (the engine re-creates its request
//! future when an op arrives) never restarts it. A request whose server is stopped while it
//! answers ends with "The model was stopped." and is not retried; the next request starts
//! the model again.
//!
//! A server with more than one slot (`[agents] local`, [`crate::local::server_slots`]) runs
//! the conversation and its sub-agents at once. Each request is pinned to a slot
//! (llama-server's `id_slot`), so the conversation keeps slot 0 and its prompt cache
//! while sub-agents read in the others ([`Slots`]), and the model may ask for several
//! tools in one answer (`parallel_tool_calls`). With one slot the request is as before.

use crate::local::{LocalSetupError, LocalTarget, STOPPED};
use crate::local_hub::{LocalEvent, LocalHub, LocalState};
use futures_util::StreamExt;
use low_providers::http::Secret;
use low_providers::openai_chat::{Dialect, OpenAiCompat};
use low_providers::{
    CacheKind, CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
    ServerInfo,
};
use low_types::{ModelInfo, ProviderKind, ServerEvent, StreamEvent};
use std::sync::{Arc, Mutex};

/// The client of the server last used: rebuilt when the server's port or key changed.
struct Client {
    port: u16,
    key: String,
    compat: Arc<OpenAiCompat>,
}

pub struct LocalProvider {
    hub: Arc<LocalHub>,
    /// Which slot of the server each conversation asks in.
    slots: Arc<Mutex<Slots>>,
    /// The local model id (`granite-4.2-3b`).
    model: String,
    /// From config, before the server measured anything.
    read_tps: Option<f32>,
    /// Hybrid recurrent model (from the header, when it was read before).
    recurrent: Mutex<bool>,
    client: Mutex<Option<Client>>,
}

impl LocalProvider {
    pub fn new(hub: Arc<LocalHub>, model: &str, read_tps: Option<f32>, recurrent: bool) -> Self {
        Self {
            hub,
            slots: Arc::default(),
            model: model.to_string(),
            read_tps,
            recurrent: Mutex::new(recurrent),
            client: Mutex::new(None),
        }
    }

    /// The client for `target`'s server.
    fn client(&self, target: &LocalTarget) -> Arc<OpenAiCompat> {
        let mut c = self.client.lock().unwrap();
        let rec = &target.record;
        if let Some(c) = c.as_ref()
            && c.port == rec.port
            && c.key == rec.api_key
        {
            return c.compat.clone();
        }
        let key = Some(Secret::new(rec.api_key.clone()));
        let mut p = OpenAiCompat::new("local", &rec.base_url, key, Dialect::LlamaServer);
        p.set_recurrent(target.recurrent);
        if let Some(tps) = target.read_tps.or(self.read_tps) {
            p.set_read_tps(tps);
        }
        *self.recurrent.lock().unwrap() = target.recurrent;
        let compat = Arc::new(p);
        *c = Some(Client {
            port: rec.port,
            key: rec.api_key.clone(),
            compat: compat.clone(),
        });
        compat
    }

    /// The client when the server is ready now; never starts it.
    fn ready_client(&self) -> Option<Arc<OpenAiCompat>> {
        if !matches!(self.hub.state(&self.model), LocalState::Ready { .. }) {
            return None;
        }
        self.client
            .lock()
            .unwrap()
            .as_ref()
            .map(|c| c.compat.clone())
    }

    /// Whether the server this request used is gone because it was stopped.
    fn stopped(&self) -> bool {
        !matches!(
            self.hub.state(&self.model),
            LocalState::Ready { .. } | LocalState::Loading { .. }
        )
    }
}

/// The slot each request of a session's conversations asks in, on a server of several
/// slots. The conversation (the requests that offer the `task` tool, or the first key
/// seen) keeps slot 0. A sub-agent (another cache key: every engine has its own) gets a
/// slot of its own from 1 up, kept while it runs: a free one first (never used, or its
/// sub-agent ended with an answer that asked for no tool), else the one used longest ago.
/// llama-server holds a request for a busy slot until that slot is free.
#[derive(Debug, Default)]
pub struct Slots {
    conversation: Option<String>,
    agents: Vec<Option<AgentSlot>>,
    clock: u64,
}

#[derive(Debug)]
struct AgentSlot {
    key: String,
    used: u64,
    ended: bool,
}

impl Slots {
    /// The slot for a request with cache key `key` on a server of `slots` slots; `None`
    /// with one slot or no key (the request is sent without one). `conversation`: the
    /// request offers the `task` tool.
    pub fn pick(&mut self, slots: u32, key: Option<&str>, conversation: bool) -> Option<u32> {
        let key = key.filter(|_| slots > 1)?;
        self.clock += 1;
        self.agents.resize_with(slots as usize - 1, || None);
        if conversation || self.conversation.is_none() || self.conversation.as_deref() == Some(key)
        {
            self.conversation = Some(key.to_string());
            for a in &mut self.agents {
                if a.as_ref().is_some_and(|a| a.key == key) {
                    *a = None;
                }
            }
            return Some(0);
        }
        let i = match self
            .agents
            .iter()
            .position(|a| a.as_ref().is_some_and(|a| a.key == key))
        {
            Some(i) => i,
            None => self
                .agents
                .iter()
                .position(|a| a.as_ref().is_none_or(|a| a.ended))
                .or_else(|| {
                    (0..self.agents.len())
                        .min_by_key(|i| self.agents[*i].as_ref().map_or(0, |a| a.used))
                })?,
        };
        self.agents[i] = Some(AgentSlot {
            key: key.to_string(),
            used: self.clock,
            ended: false,
        });
        Some(i as u32 + 1)
    }

    /// The sub-agent of `key` answered without asking for a tool: it ended, and its slot is
    /// free for the next one.
    pub fn ended(&mut self, key: &str) {
        for a in self.agents.iter_mut().flatten() {
            if a.key == key {
                a.ended = true;
            }
        }
    }
}

fn stopped_error() -> ProviderError {
    ProviderError::Other(STOPPED.into())
}

/// An answer's stream, watched for its model being stopped.
struct Watch {
    inner: EventStream,
    events: tokio::sync::broadcast::Receiver<LocalEvent>,
    hub: Arc<LocalHub>,
    model: String,
    finished: bool,
    /// A sub-agent's slot and cache key: freed when its answer asks for no tool.
    agent: Option<(Arc<Mutex<Slots>>, String)>,
}

impl Watch {
    /// The model's server is not there (stopped) any more.
    fn gone(&self) -> bool {
        !matches!(
            self.hub.state(&self.model),
            LocalState::Ready { .. } | LocalState::Loading { .. }
        )
    }
}

#[async_trait::async_trait]
impl Provider for LocalProvider {
    fn id(&self) -> &str {
        "local"
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::LlamaServer
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        match self.ready_client() {
            Some(c) => c.list_models().await,
            None => Ok(Vec::new()),
        }
    }

    async fn stream(
        &self,
        mut req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let target = match self.hub.ensure(&self.model, &cancel).await {
            Ok(t) => t,
            Err(LocalSetupError::Cancelled) => return Err(ProviderError::Cancelled),
            Err(LocalSetupError::Stopped) => return Err(stopped_error()),
            Err(e) => return Err(ProviderError::Other(e.to_string())),
        };
        let compat = self.client(&target);
        let conversation = req.tools.iter().any(|t| t.name == "task");
        let slot = self.slots.lock().unwrap().pick(
            crate::local::server_slots(&self.model),
            req.cache_key.as_deref(),
            conversation,
        );
        let agent = match (slot, req.cache_key.clone()) {
            (Some(n), key) => {
                req.extra.insert("id_slot".into(), serde_json::json!(n));
                req.extra
                    .insert("parallel_tool_calls".into(), serde_json::json!(true));
                key.filter(|_| n > 0).map(|k| (self.slots.clone(), k))
            }
            (None, _) => None,
        };
        // Told when the model is stopped while it answers.
        let events = self.hub.subscribe();
        let inner = match compat.stream(req, cancel.clone()).await {
            Ok(s) => s,
            Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
            Err(_) if self.stopped() => return Err(stopped_error()),
            Err(e) => return Err(e),
        };
        let watch = Watch {
            inner,
            events,
            hub: self.hub.clone(),
            model: self.model.clone(),
            finished: false,
            agent,
        };
        // A stream broken by a stop says so, once, and is not retried.
        let mapped = futures_util::stream::unfold(watch, |mut w| async move {
            if w.finished {
                return None;
            }
            let next = loop {
                tokio::select! {
                    ev = w.inner.next() => break ev,
                    ev = w.events.recv() => match ev {
                        Ok(LocalEvent { model, event: ServerEvent::Exited { .. } })
                            if model == w.model && w.gone() =>
                        {
                            w.finished = true;
                            return Some((Err(stopped_error()), w));
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            // The hub is gone; follow the stream alone.
                            break w.inner.next().await;
                        }
                        _ => {}
                    },
                }
            };
            let item = match next {
                Some(Ok(ev)) => {
                    if let StreamEvent::Finished { stop, .. } = &ev {
                        w.finished = true;
                        if *stop != low_types::StopReason::ToolUse
                            && let Some((slots, key)) = &w.agent
                        {
                            slots.lock().unwrap().ended(key);
                        }
                    }
                    Ok(ev)
                }
                Some(Err(ProviderError::Cancelled)) => {
                    w.finished = true;
                    Err(ProviderError::Cancelled)
                }
                Some(Err(e)) => {
                    w.finished = true;
                    Err(if w.gone() { stopped_error() } else { e })
                }
                // Ended without finishing: cut off.
                None if w.gone() => {
                    w.finished = true;
                    Err(stopped_error())
                }
                None => return None,
            };
            Some((item, w))
        });
        Ok(Box::pin(mapped))
    }

    async fn count_tokens(&self, req: &ChatRequest) -> Result<Option<u32>, ProviderError> {
        match self.ready_client() {
            Some(c) => c.count_tokens(req).await,
            None => Ok(None),
        }
    }

    async fn server_info(&self) -> Result<ServerInfo, ProviderError> {
        match self.ready_client() {
            Some(c) => c.server_info().await,
            None => Ok(ServerInfo::default()),
        }
    }

    fn cache_profile(&self) -> CacheProfile {
        if let Some(c) = self.client.lock().unwrap().as_ref() {
            return c.compat.cache_profile();
        }
        CacheProfile {
            kind: CacheKind::LocalKv,
            read_tps: self.read_tps.unwrap_or(100.0),
            strict_history: false,
            recurrent: *self.recurrent.lock().unwrap(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Slots;

    #[test]
    fn one_slot_or_no_key_pins_nothing() {
        let mut s = Slots::default();
        assert_eq!(s.pick(1, Some("a"), true), None);
        assert_eq!(s.pick(1, Some("b"), false), None);
        assert_eq!(s.pick(4, None, true), None);
    }

    #[test]
    fn the_conversation_keeps_slot_zero_and_each_sub_agent_its_own() {
        let mut s = Slots::default();
        // The conversation asks first, offering `task`.
        assert_eq!(s.pick(4, Some("parent"), true), Some(0));
        // Three sub-agents at once: slots 1 to 3, each kept across its requests.
        assert_eq!(s.pick(4, Some("a"), false), Some(1));
        assert_eq!(s.pick(4, Some("b"), false), Some(2));
        assert_eq!(s.pick(4, Some("c"), false), Some(3));
        assert_eq!(s.pick(4, Some("b"), false), Some(2));
        assert_eq!(s.pick(4, Some("a"), false), Some(1));
        // The parent never moves, whatever its tools.
        assert_eq!(s.pick(4, Some("parent"), false), Some(0));
        // "b" ended: the next sub-agent takes its slot, not a running one's.
        s.ended("b");
        assert_eq!(s.pick(4, Some("d"), false), Some(2));
        // None ended: the one used longest ago ("c").
        assert_eq!(s.pick(4, Some("e"), false), Some(3));
        // A new conversation key that offers `task` (a fork, a new session on the same
        // provider) takes slot 0.
        assert_eq!(s.pick(4, Some("parent-2"), true), Some(0));
        assert_eq!(s.pick(4, Some("parent"), false), Some(1), "now a stranger");
    }

    #[test]
    fn the_first_key_is_the_conversation_when_none_offers_task() {
        let mut s = Slots::default();
        assert_eq!(s.pick(3, Some("first"), false), Some(0));
        assert_eq!(s.pick(3, Some("first"), false), Some(0));
        assert_eq!(s.pick(3, Some("other"), false), Some(1));
    }
}
