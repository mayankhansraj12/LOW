//! The provider of a `local/<id>` session: it asks the local models hub
//! ([`crate::local_hub`]) for the model's server before each request, so a session opens
//! without starting one, and talks to that server as an OpenAI-compatible one.
//!
//! The load runs in the hub, so a request given up (the engine re-creates its request
//! future when an op arrives) never restarts it. A request whose server is stopped while it
//! answers ends with "The model was stopped." and is not retried; the next request starts
//! the model again.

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
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let target = match self.hub.ensure(&self.model, &cancel).await {
            Ok(t) => t,
            Err(LocalSetupError::Cancelled) => return Err(ProviderError::Cancelled),
            Err(LocalSetupError::Stopped) => return Err(stopped_error()),
            Err(e) => return Err(ProviderError::Other(e.to_string())),
        };
        let compat = self.client(&target);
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
                    w.finished = matches!(ev, StreamEvent::Finished { .. });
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
