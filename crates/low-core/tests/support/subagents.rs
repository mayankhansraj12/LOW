//! Models for sub-agent tests (plan-parallel-agents 6.1): [`by_task`] sends each request to
//! the model whose needle its first user message holds (a sub-agent's first user message
//! is its prompt), so sub-agents that run at once each follow their own script; a
//! [`Scripted`] model can answer late, hang, or fail. [`Seen`] counts how many requests
//! run at once and when each started.
//!
//! No network.

#![allow(dead_code)]

use futures_util::StreamExt;
use low_providers::mock::{MockProvider, MockReply};
use low_providers::{
    CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
};
use low_types::{ModelInfo, ProviderKind, Role};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The text of a request's first user message.
pub fn first_user(req: &ChatRequest) -> String {
    req.messages
        .iter()
        .find(|m| m.role == Role::User)
        .map(|m| m.text())
        .unwrap_or_default()
}

/// Requests in flight and their starts.
#[derive(Default)]
pub struct Seen {
    pub now: AtomicUsize,
    pub most: AtomicUsize,
    /// (whose: the needle, or `parent`; when it started), in order.
    pub started: Mutex<Vec<(String, tokio::time::Instant)>>,
}

impl Seen {
    pub fn most(&self) -> usize {
        self.most.load(Ordering::SeqCst)
    }

    /// The needles whose requests started, in order (the parent's left out).
    pub fn order(&self) -> Vec<String> {
        self.started
            .lock()
            .unwrap()
            .iter()
            .filter(|(w, _)| w != "parent")
            .map(|(w, _)| w.clone())
            .collect()
    }
}

struct InFlight(Arc<Seen>);

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.now.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Sends a request to the model of the first needle its first user message holds, else to
/// `parent`.
pub struct ByTask {
    parent: Arc<dyn Provider>,
    routes: Vec<(String, Arc<dyn Provider>)>,
    pub seen: Arc<Seen>,
}

pub fn by_task(parent: Arc<dyn Provider>, routes: Vec<(&str, Arc<dyn Provider>)>) -> Arc<ByTask> {
    Arc::new(ByTask {
        parent,
        routes: routes
            .into_iter()
            .map(|(n, p)| (n.to_string(), p))
            .collect(),
        seen: Arc::new(Seen::default()),
    })
}

#[async_trait::async_trait]
impl Provider for ByTask {
    fn id(&self) -> &str {
        "mock"
    }
    fn kind(&self) -> ProviderKind {
        self.parent.kind()
    }
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        self.parent.list_models().await
    }
    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let first = first_user(&req);
        let (who, to) = match self.routes.iter().find(|(n, _)| first.contains(n.as_str())) {
            Some((n, p)) => (n.clone(), p.clone()),
            None => ("parent".to_string(), self.parent.clone()),
        };
        self.seen
            .started
            .lock()
            .unwrap()
            .push((who, tokio::time::Instant::now()));
        let now = self.seen.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.seen.most.fetch_max(now, Ordering::SeqCst);
        let guard = InFlight(self.seen.clone());
        let inner = to.stream(req, cancel).await?;
        Ok(Box::pin(inner.map(move |e| {
            let _ = &guard;
            e
        })))
    }
    fn cache_profile(&self) -> CacheProfile {
        self.parent.cache_profile()
    }
}

/// What a [`Scripted`] model does for one request.
pub enum Step {
    /// Answer at once.
    Reply(MockReply),
    /// Answer after a while (a stop ends the wait).
    After(Duration, MockReply),
    /// Never answer: wait until the request is cancelled.
    Hang,
    /// Fail before anything streams.
    Fail(ProviderError),
}

/// A model that follows its script, one step a request; past its end it hangs.
#[derive(Default)]
pub struct Scripted {
    steps: Mutex<VecDeque<Step>>,
    /// Requests asked.
    pub asked: AtomicUsize,
    /// Requests that wait now (a hang or a pause).
    pub waiting: Arc<AtomicUsize>,
    /// When each failure was given.
    pub failed_at: Mutex<Vec<tokio::time::Instant>>,
    pub requests: Mutex<Vec<ChatRequest>>,
}

impl Scripted {
    pub fn new(steps: impl IntoIterator<Item = Step>) -> Arc<Self> {
        Arc::new(Scripted {
            steps: Mutex::new(steps.into_iter().collect()),
            ..Default::default()
        })
    }

    pub fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    pub fn waiting(&self) -> usize {
        self.waiting.load(Ordering::SeqCst)
    }
}

struct Waiting(Arc<AtomicUsize>);

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl Provider for Scripted {
    fn id(&self) -> &str {
        "mock"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::Mock
    }
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![ModelInfo::simple("mock-model", 32_768)])
    }
    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.requests.lock().unwrap().push(req.clone());
        let step = self.steps.lock().unwrap().pop_front().unwrap_or(Step::Hang);
        let wait = |pause: Option<Duration>| {
            self.waiting.fetch_add(1, Ordering::SeqCst);
            let guard = Waiting(self.waiting.clone());
            let cancel = cancel.clone();
            async move {
                let _guard = guard;
                match pause {
                    Some(p) => tokio::select! {
                        _ = tokio::time::sleep(p) => Ok(()),
                        _ = cancel.cancelled() => Err(ProviderError::Cancelled),
                    },
                    None => {
                        cancel.cancelled().await;
                        Err(ProviderError::Cancelled)
                    }
                }
            }
        };
        let reply = match step {
            Step::Reply(r) => r,
            Step::After(pause, r) => {
                wait(Some(pause)).await?;
                r
            }
            Step::Hang => {
                wait(None).await?;
                unreachable!("a hang ends cancelled")
            }
            Step::Fail(e) => {
                self.failed_at
                    .lock()
                    .unwrap()
                    .push(tokio::time::Instant::now());
                return Err(e);
            }
        };
        MockProvider::new([reply]).stream(req, cancel).await
    }
    fn cache_profile(&self) -> CacheProfile {
        MockProvider::new([]).cache_profile()
    }
}
