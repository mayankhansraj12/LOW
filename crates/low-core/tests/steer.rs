//! Steering (plan-frontier 3.3, plan-finish F4-08): text sent with `Op::Steer` while a
//! turn runs rides on the step's results when tools ran, becomes the next message when
//! the model was writing its last answer, and is a plain message when nothing runs. A
//! steer that names a waiting message takes it from the queue in one step.
//!
//! The model is the scripted mock, slowed where the steer must arrive mid-request; no
//! network, a temporary `LOW_HOME`.

mod steer {
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{EngineConfig, EngineHandle, spawn};
    use low_core::permissions::AutoBasis;
    use low_providers::mock::{MockProvider, MockReply};
    use low_providers::{CancellationToken, ChatRequest, EventStream, Provider, ProviderError};
    use low_types::{
        ContentBlock, Event, Message, ModelRef, Op, Origin, PermissionMode, ProviderKind, Role,
    };
    use serde_json::json;
    use std::collections::VecDeque;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(20);
    /// Long enough for an op sent after the message to arrive while its request runs.
    const SLOW: Duration = Duration::from_millis(400);

    /// The mock, with each request waiting first for the next of `delays` (none after).
    struct Slow {
        inner: Arc<MockProvider>,
        delays: Mutex<VecDeque<Duration>>,
    }

    #[async_trait::async_trait]
    impl Provider for Slow {
        fn id(&self) -> &str {
            "mock"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::Mock
        }
        async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, ProviderError> {
            self.inner.list_models().await
        }
        async fn stream(
            &self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<EventStream, ProviderError> {
            let wait = self.delays.lock().unwrap().pop_front();
            if let Some(wait) = wait {
                tokio::time::sleep(wait).await;
            }
            self.inner.stream(req, cancel).await
        }
        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.inner.cache_profile()
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-steer-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("notes.txt"), "the secret is 42\n").unwrap();
        d
    }

    fn config(provider: Arc<dyn Provider>, cwd: &Path) -> EngineConfig {
        let home = cwd.join(".lowhome");
        EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            provider,
            kind: ProviderKind::Mock,
            model: "mock-model".into(),
            model_ref: ModelRef::new("mock", "mock-model"),
            window: 32_768,
            max_output: 1024,
            thinking: None,
            sampling: SamplingProfiles::default(),
            reasoning: None,
            mode: PermissionMode::Ask,
            auto_allowed: false,
            auto_basis: AutoBasis::None,
            allow_all_acked: Default::default(),
            trusted: false,
            cwd: cwd.to_path_buf(),
            config: Config::default(),
            paths: Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None),
            headless: true,
            max_steps: 10,
            read_tps: Some(1000.0),
            strict_history: false,
            system_extra: None,
            server: None,
            resume: None,
            pricing: None,
            sandbox_roots: Vec::new(),
        }
    }

    /// An engine on the mock's `replies`, its requests waiting `delays` in order.
    fn start(
        name: &str,
        replies: Vec<MockReply>,
        delays: &[Duration],
    ) -> (PathBuf, Arc<MockProvider>, EngineHandle) {
        let dir = tmp(name);
        let mock = Arc::new(MockProvider::new(replies));
        let slow = Arc::new(Slow {
            inner: mock.clone(),
            delays: Mutex::new(delays.iter().copied().collect()),
        });
        let handle = spawn(config(slow, &dir));
        (dir, mock, handle)
    }

    /// Events until `n` turns have finished.
    async fn turns(rx: &mut mpsc::UnboundedReceiver<Event>, n: usize) -> Vec<Event> {
        let mut seen = Vec::new();
        let mut left = n;
        tokio::time::timeout(PATIENCE, async {
            while let Some(e) = rx.recv().await {
                let end = matches!(e, Event::TurnFinished { .. });
                seen.push(e);
                if end {
                    left -= 1;
                    if left == 0 {
                        break;
                    }
                }
            }
        })
        .await
        .expect("the turns end in time");
        seen
    }

    fn read_call(id: &str) -> MockReply {
        MockReply::tool(id, "read", json!({"path": "notes.txt"}))
    }

    fn texts(m: &Message) -> Vec<String> {
        m.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn requests(mock: &MockProvider) -> Vec<ChatRequest> {
        mock.requests.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn a_steer_while_tools_run_rides_on_the_steps_results() {
        let (dir, mock, handle) = start(
            "results",
            vec![read_call("c1"), MockReply::text("It is 42, and today.")],
            &[SLOW],
        );
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("what is the secret?"));
        handle.send(Op::Steer {
            text: "also say what day it is".into(),
            queued: None,
        });
        let events = turns(&mut rx, 1).await;

        let reqs = requests(&mock);
        assert_eq!(reqs.len(), 2, "one turn, two requests");
        let last = reqs[1].messages.last().unwrap();
        assert_eq!(last.role, Role::User);
        assert!(matches!(last.content[0], ContentBlock::ToolResult { .. }));
        assert_eq!(
            texts(last),
            ["also say what day it is"],
            "after the results"
        );
        // The first request's messages are a prefix of the second's.
        let (a, b) = (&reqs[0].messages, &reqs[1].messages);
        assert_eq!(a[..], b[..a.len()]);

        let steered: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == Origin::ToolResults => {
                    Some(i.shown.steer.clone())
                }
                _ => None,
            })
            .collect();
        assert_eq!(steered, [Some("also say what day it is".to_string())]);
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_steer_while_the_last_answer_is_written_is_the_next_message() {
        let (dir, mock, handle) = start(
            "answer",
            vec![MockReply::text("Hello."), MockReply::text("Shorter: hi.")],
            &[SLOW],
        );
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("say hello"));
        handle.send(Op::Steer {
            text: "shorter please".into(),
            queued: None,
        });
        let events = turns(&mut rx, 2).await;

        let reqs = requests(&mock);
        assert_eq!(reqs.len(), 2);
        let last = reqs[1].messages.last().unwrap();
        assert_eq!(texts(last), ["shorter please"]);
        let users: Vec<String> = events
            .iter()
            .filter_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == Origin::User => {
                    Some(i.message.text().to_string())
                }
                _ => None,
            })
            .collect();
        assert_eq!(users, ["say hello", "shorter please"]);
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_steer_with_nothing_running_is_a_plain_message() {
        let (dir, mock, handle) = start("idle", vec![MockReply::text("Sure.")], &[]);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::Steer {
            text: "go on".into(),
            queued: None,
        });
        turns(&mut rx, 1).await;
        let reqs = requests(&mock);
        assert_eq!(reqs.len(), 1);
        assert_eq!(texts(reqs[0].messages.last().unwrap()), ["go on"]);
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_steer_naming_a_waiting_message_takes_it_from_the_queue_in_one_step() {
        let (dir, mock, handle) = start(
            "queued",
            vec![read_call("c1"), MockReply::text("42, in short.")],
            &[SLOW],
        );
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("what is the secret?"));
        handle.send(Op::user("keep it short"));
        // The second waits; its id comes with the queue's list.
        let id = tokio::time::timeout(PATIENCE, async {
            loop {
                if let Some(Event::Queued { messages }) = rx.recv().await
                    && let [m] = &messages[..]
                {
                    assert_eq!(m.text, "keep it short");
                    break m.id;
                }
            }
        })
        .await
        .unwrap();
        handle.send(Op::Steer {
            text: "keep it short".into(),
            queued: Some(id),
        });
        let events = turns(&mut rx, 1).await;
        assert!(
            events.iter().any(|e| matches!(
                e,
                Event::Queued { messages } if messages.is_empty()
            )),
            "the queue is told it no longer holds the message"
        );
        let reqs = requests(&mock);
        assert_eq!(reqs.len(), 2);
        assert_eq!(
            texts(reqs[1].messages.last().unwrap()),
            ["keep it short"],
            "on the step's results"
        );
        // Nothing else runs: the message was taken, not sent twice.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(requests(&mock).len(), 2);
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_steer_into_an_interrupted_step_waits_for_the_next_message() {
        let (dir, mock, handle) = start(
            "interrupt",
            vec![read_call("c1"), MockReply::text("Stopped, then this.")],
            &[SLOW],
        );
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("what is the secret?"));
        handle.send(Op::Steer {
            text: "never mind, list the files".into(),
            queued: None,
        });
        handle.send(Op::Interrupt);
        turns(&mut rx, 2).await;
        // The interrupted request never reached the model; the next turn's first did, and
        // ends with the steer as its message.
        let reqs = requests(&mock);
        let last = reqs[0].messages.last().unwrap();
        assert_eq!(last.role, Role::User);
        assert_eq!(texts(last), ["never mind, list the files"]);
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
