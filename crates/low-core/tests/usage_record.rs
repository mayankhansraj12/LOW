//! The engine records every model request once: in the session log and in the usage sink,
//! with what it cost, and counts it in the session's totals. The invariant: the `turn`,
//! `sub_agent` and `compaction` records of a root session sum to its `SessionStats`.
//!
//! Every model is scripted ([`Scripted`]); no network, no server, a temporary `LOW_HOME`.

mod usage_record {
    use futures_util::StreamExt;
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{
        EngineConfig, EngineHandle, Extras, ModelFacts, ModelSource, ModelSwap, project_key,
        spawn_with,
    };
    use low_core::permissions::AutoBasis;
    use low_core::usage::MemorySink;
    use low_providers::mock::{MockProvider, MockReply};
    use low_providers::{
        CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
    };
    use low_types::{
        Billing, BlockKind, Command, Event, ModelInfo, ModelRef, Op, PermissionMode, ProviderKind,
        ServerEvent, SessionStats, Snapshot, StreamEvent, TurnStats, Usage, UsageKind, UsageRecord,
    };
    use serde_json::{Value, json};
    use std::collections::VecDeque;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(10);
    const SUMMARY: &str = "## Goal\nAnswer questions about the notes; nothing else is in progress.";

    /// What a scripted request does.
    enum Step {
        /// Answer, with the mock's rough usage or this one.
        Reply(MockReply, Option<Usage>),
        /// Fail before anything streams.
        Fail(ProviderError),
        /// Start, say what the prompt cost (`PromptUsage`) and a word, then wait for the
        /// interrupt.
        Cut(Usage),
    }

    /// A model that follows its script; requests whose system prompt is a sub-agent's go
    /// to `child`'s script.
    #[derive(Default)]
    struct Scripted {
        steps: Mutex<VecDeque<Step>>,
        child: Mutex<VecDeque<Step>>,
        kind: Option<ProviderKind>,
        /// The pre-warms seen (one output token).
        prewarms: Mutex<u32>,
        /// A provider-side prompt cache (the engine judges what each request read back).
        cached: bool,
    }

    impl Scripted {
        fn new(steps: impl IntoIterator<Item = Step>) -> Self {
            Self {
                steps: Mutex::new(steps.into_iter().collect()),
                ..Default::default()
            }
        }

        fn with_child(self, steps: impl IntoIterator<Item = Step>) -> Self {
            self.child.lock().unwrap().extend(steps);
            self
        }

        fn local(mut self) -> Self {
            self.kind = Some(ProviderKind::LlamaServer);
            self
        }

        fn cached(mut self) -> Self {
            self.cached = true;
            self
        }
    }

    fn reply(text: &str) -> Step {
        Step::Reply(MockReply::text(text), None)
    }

    #[async_trait::async_trait]
    impl Provider for Scripted {
        fn id(&self) -> &str {
            "mock"
        }
        fn kind(&self) -> ProviderKind {
            self.kind.unwrap_or(ProviderKind::Mock)
        }
        async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
            Ok(vec![ModelInfo::simple("mock-model", 32_768)])
        }
        async fn stream(
            &self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<EventStream, ProviderError> {
            if req.max_output == 1 {
                *self.prewarms.lock().unwrap() += 1;
                let mock = MockProvider::new([MockReply::text("")]).with_usage([Usage {
                    input: 700,
                    output: 1,
                    ..Default::default()
                }]);
                return mock.stream(req, cancel).await;
            }
            let queue = if req.system.contains("LOW sub-agent") {
                &self.child
            } else {
                &self.steps
            };
            let step = queue
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| ProviderError::Other("script exhausted".into()))?;
            match step {
                Step::Reply(r, usage) => {
                    let mock = MockProvider::new([r]).with_usage(usage);
                    mock.stream(req, cancel).await
                }
                Step::Fail(e) => Err(e),
                Step::Cut(usage) => {
                    let events = vec![
                        StreamEvent::Started {
                            model: "mock-model".into(),
                            notes: false,
                        },
                        StreamEvent::PromptUsage { usage },
                        StreamEvent::BlockStart {
                            index: 0,
                            kind: BlockKind::Text,
                        },
                        StreamEvent::TextDelta {
                            index: 0,
                            text: "Partly ".into(),
                        },
                    ];
                    let end = futures_util::stream::once(async move {
                        cancel.cancelled().await;
                        Err(ProviderError::Cancelled)
                    });
                    Ok(Box::pin(
                        futures_util::stream::iter(events.into_iter().map(Ok)).chain(end),
                    ))
                }
            }
        }
        fn cache_profile(&self) -> CacheProfile {
            let mut mock = MockProvider::new([]);
            if self.cached {
                mock.cache = low_providers::CacheKind::AutoPrefix;
            }
            mock.cache_profile()
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-usage-record-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn config(provider: Arc<dyn Provider>, cwd: &Path) -> EngineConfig {
        let home = cwd.join(".lowhome");
        EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            kind: provider.kind(),
            provider,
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
            pricing: Some(low_core::pricing::fixed(1.0, 2.0)),
            sandbox_roots: Vec::new(),
        }
    }

    fn with_sink(cfg: EngineConfig, sink: &Arc<MemorySink>) -> EngineHandle {
        spawn_with(
            cfg,
            Extras {
                usage: Some(sink.clone()),
                ..Default::default()
            },
        )
    }

    async fn until(
        rx: &mut mpsc::UnboundedReceiver<Event>,
        done: impl Fn(&Event) -> bool,
    ) -> Vec<Event> {
        let mut seen = Vec::new();
        tokio::time::timeout(PATIENCE, async {
            while let Some(e) = rx.recv().await {
                let end = done(&e);
                seen.push(e);
                if end {
                    break;
                }
            }
        })
        .await
        .expect("in time");
        seen
    }

    async fn turn(
        handle: &EngineHandle,
        rx: &mut mpsc::UnboundedReceiver<Event>,
        text: &str,
    ) -> Vec<Event> {
        handle.send(Op::user(text));
        until(rx, |e| matches!(e, Event::TurnFinished { .. })).await
    }

    fn finished_stats(events: &[Event]) -> TurnStats {
        events
            .iter()
            .rev()
            .find_map(|e| match e {
                Event::TurnFinished { stats, .. } => Some(stats.clone()),
                _ => None,
            })
            .expect("a finished turn")
    }

    fn session_log(paths: &Paths, cwd: &Path, snap: &Snapshot) -> PathBuf {
        paths
            .sessions_dir()
            .join(project_key(cwd))
            .join(format!("{}.jsonl", snap.session.id.0))
    }

    /// The `Record::Usage` lines of a session log, in order.
    fn logged(path: &Path) -> Vec<UsageRecord> {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter(|l| l.starts_with(r#"{"t":"usage""#))
            .map(|l| {
                let v: Value = serde_json::from_str(l).unwrap();
                serde_json::from_value(v["r"].clone()).unwrap()
            })
            .collect()
    }

    /// The session's totals as its records say them: requests, tokens, cost, unpriced.
    fn summed(records: &[UsageRecord], root: &low_types::SessionId) -> (u32, Usage, f64, u32) {
        let mut usage = Usage::default();
        let (mut requests, mut cost, mut unpriced) = (0, 0.0, 0);
        for r in records.iter().filter(|r| r.root_session() == Some(root)) {
            if matches!(
                r.kind,
                UsageKind::Turn | UsageKind::SubAgent | UsageKind::Compaction
            ) {
                requests += r.requests;
                usage.add(&r.usage);
                cost += r.cost_usd.unwrap_or(0.0);
                unpriced += u32::from(r.unpriced());
            }
        }
        (requests, usage, cost, unpriced)
    }

    /// The invariant, live: what the records add up to is what the session shows.
    fn assert_sums_to(records: &[UsageRecord], root: &low_types::SessionId, s: &SessionStats) {
        let (requests, usage, cost, unpriced) = summed(records, root);
        assert_eq!(requests, s.requests, "requests");
        assert_eq!(usage, s.usage, "tokens");
        assert!(
            (cost - s.cost_usd).abs() < 1e-9,
            "cost {cost} vs {}",
            s.cost_usd
        );
        assert_eq!(unpriced, s.unpriced, "unpriced");
    }

    #[tokio::test]
    async fn every_request_is_recorded_once_in_the_log_and_the_sink_and_seq_resumes() {
        let dir = tmp("once");
        std::fs::write(dir.join("notes.txt"), "the secret is 42\n").unwrap();
        let model = Arc::new(Scripted::new([
            Step::Reply(
                MockReply::tool("c1", "read", json!({"path": "notes.txt"})),
                None,
            ),
            reply("The secret is 42."),
            reply(SUMMARY),
        ]));
        let sink = Arc::new(MemorySink::default());
        let cfg = config(model, &dir);
        let paths = cfg.paths.clone();
        let handle = with_sink(cfg, &sink);
        let (snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "what is the secret?").await;
        // Each request is told with its cost, and the turn sums them.
        let told: Vec<f64> = events
            .iter()
            .filter_map(|e| match e {
                Event::Usage { cost_usd, .. } => *cost_usd,
                _ => None,
            })
            .collect();
        assert_eq!(told.len(), 2);
        let stats = finished_stats(&events);
        assert_eq!(stats.requests, 2);
        assert!((stats.cost_usd.unwrap() - told.iter().sum::<f64>()).abs() < 1e-12);
        handle.send(Op::Command {
            command: Command::Compact,
        });
        until(&mut rx, |e| {
            matches!(e, Event::CompactionFinished { ok: true, .. })
        })
        .await;
        let live = handle.attach().await.unwrap().0.stats;
        handle.send(Op::Shutdown);
        handle.closed().await;

        let records = sink.records();
        let log = session_log(&paths, &dir, &snap);
        assert_eq!(logged(&log), records, "the same records in both places");
        let seen: Vec<_> = records.iter().map(|r| (r.kind, r.turn, r.seq)).collect();
        assert_eq!(
            seen,
            [
                (UsageKind::Turn, Some(1), 1),
                (UsageKind::Turn, Some(1), 2),
                (UsageKind::Compaction, None, 3),
            ]
        );
        for r in &records {
            assert_eq!(r.session.as_ref(), Some(&snap.session.id));
            assert_eq!(
                (r.provider.as_str(), r.model.as_str()),
                ("mock", "mock-model")
            );
            assert_eq!(r.billing, Billing::Metered);
            assert!(r.price.as_deref().unwrap().starts_with("fixed:"));
            assert_eq!(r.project, dir.display().to_string());
            assert!(!r.partial && r.cost_usd.is_some());
        }
        assert_sums_to(&records, &snap.session.id, &live);

        // A resumed session goes on from the last number.
        let loaded = low_core::session::load(&log).unwrap();
        assert_eq!(loaded.usage_seq, 3);
        assert_eq!(
            (loaded.stats.requests, &loaded.stats.usage),
            (3, &live.usage)
        );
        let model = Arc::new(Scripted::new([reply("Still 42.")]));
        let sink = Arc::new(MemorySink::default());
        let handle = with_sink(
            EngineConfig {
                resume: Some(loaded),
                ..config(model, &dir)
            },
            &sink,
        );
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "again?").await;
        handle.send(Op::Shutdown);
        let again = sink.records();
        assert_eq!(again.len(), 1);
        assert_eq!((again[0].seq, again[0].turn), (4, Some(2)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_default_sink_is_the_ledger() {
        let dir = tmp("ledger");
        let model = Arc::new(Scripted::new([reply("hello")]));
        let cfg = config(model, &dir);
        let paths = cfg.paths.clone();
        let handle = spawn_with(cfg, Extras::default());
        let (snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "hi").await;
        handle.send(Op::Shutdown);
        handle.closed().await;
        let logged = logged(&session_log(&paths, &dir, &snap));
        let day = &logged[0].day;
        let ledger = low_core::usage::ledger::ledger_path(
            &paths.usage_dir(),
            low_core::usage::ledger::month_of(day),
        );
        let (records, skipped) = low_core::usage::ledger::read_ledger(&ledger).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(records, logged);
        assert_eq!(records[0].kind, UsageKind::Turn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The sub-agent's requests are its own `sub_agent` records naming the parent; the
    /// parent writes none for them, and its turn counts each, the child's compaction too.
    #[tokio::test]
    async fn a_sub_agents_records_name_the_parent_and_sum_into_its_turn() {
        let dir = tmp("child");
        let model = Arc::new(
            Scripted::new([
                Step::Reply(
                    MockReply::tool(
                        "t1",
                        "task",
                        json!({"description": "Look", "prompt": "Where is it?"}),
                    ),
                    None,
                ),
                reply("It is in notes.txt."),
            ])
            .with_child([
                // Too long at first: the child compacts in its turn, then answers.
                Step::Fail(ProviderError::ContextOverflow("too long".into())),
                reply(SUMMARY),
                Step::Reply(
                    MockReply::text("Report: notes.txt"),
                    Some(Usage {
                        web_searches: 0,
                        cache_write_reported: None,
                        input: 300,
                        cache_read: 1000,
                        cache_write: 200,
                        output: 40,
                        reasoning: Some(10),
                        cache_write_long: Some(50),
                    }),
                ),
            ]),
        );
        let sink = Arc::new(MemorySink::default());
        let cfg = config(model, &dir);
        let paths = cfg.paths.clone();
        let handle = with_sink(cfg, &sink);
        let (snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "find it").await;
        let stats = finished_stats(&events);
        let live = handle.attach().await.unwrap().0.stats;
        handle.send(Op::Shutdown);
        handle.closed().await;

        let records = sink.records();
        let root = &snap.session.id;
        let (mine, theirs): (Vec<_>, Vec<_>) = records
            .iter()
            .partition(|r| r.session.as_ref() == Some(root));
        assert_eq!(
            mine.iter().map(|r| r.kind).collect::<Vec<_>>(),
            [UsageKind::Turn, UsageKind::Turn]
        );
        assert!(mine.iter().all(|r| r.parent.is_none()));
        assert_eq!(
            theirs.len(),
            2,
            "the child's summary and its answer: {theirs:?}"
        );
        for r in &theirs {
            assert_eq!(r.kind, UsageKind::SubAgent);
            assert_eq!(r.parent.as_ref(), Some(root));
            assert_eq!(r.root_session(), Some(root));
            assert_eq!(r.turn, Some(1), "the child's own turn");
        }
        assert_eq!(theirs[1].usage.cache_write_long, Some(50));
        // The parent's log holds its own records only.
        let parent_log = session_log(&paths, &dir, &snap);
        assert_eq!(logged(&parent_log).len(), 2);
        assert!(
            logged(&parent_log)
                .iter()
                .all(|r| r.kind == UsageKind::Turn)
        );
        // The child's log, in the parent session's `agents/` folder, holds the child's.
        let agents = parent_log.with_extension("").join("agents");
        let child_log = std::fs::read_dir(&agents)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .expect("the child's log");
        assert_eq!(logged(&child_log).len(), 2);

        // The turn is all four; the session is the turn; both are the records' sum.
        assert_eq!(stats.requests, 4);
        assert_sums_to(&records, root, &live);
        let (_, usage, cost, _) = summed(&records, root);
        assert_eq!(stats.usage, usage);
        assert!((stats.cost_usd.unwrap() - cost).abs() < 1e-9);
        // The summary is no step of the child's.
        let detail = events
            .iter()
            .find_map(|e| match e {
                Event::ToolFinished { call, summary } if call == "t1" => summary.detail.clone(),
                _ => None,
            })
            .unwrap();
        assert!(detail.starts_with("1 step · "), "{detail}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sub-agent's records name its task (`agent`), so siblings of one batch can be told
    /// apart; the session's own records name none.
    #[tokio::test]
    async fn usage_records_name_the_sub_agent() {
        let dir = tmp("named");
        let task = |id: &str, description: &str| low_types::ContentBlock::ToolUse {
            id: id.into(),
            name: "task".into(),
            raw: None,
            input: json!({"description": description, "prompt": format!("{description}, then report.")}),
        };
        let model = Arc::new(
            Scripted::new([
                Step::Reply(
                    MockReply {
                        blocks: vec![task("t1", "Find the lexer"), task("t2", "Read the docs")],
                        stop: low_types::StopReason::ToolUse,
                    },
                    None,
                ),
                reply("Both found."),
            ])
            .with_child([reply("Report."), reply("Report.")]),
        );
        let sink = Arc::new(MemorySink::default());
        let handle = with_sink(config(model, &dir), &sink);
        let (snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "find both").await;
        handle.send(Op::Shutdown);
        handle.closed().await;

        let records = sink.records();
        let root = &snap.session.id;
        let mut named: Vec<&str> = Vec::new();
        for r in &records {
            if r.session.as_ref() == Some(root) {
                assert_eq!(r.agent, None, "the session's own");
            } else {
                assert_eq!(r.kind, UsageKind::SubAgent);
                named.push(r.agent.as_deref().expect("named"));
            }
        }
        named.sort();
        assert_eq!(named, ["Find the lexer", "Read the docs"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_in_turn_compaction_joins_its_turn_and_the_invariant_holds_after_a_resume() {
        let dir = tmp("compact");
        let model = Arc::new(Scripted::new([
            Step::Fail(ProviderError::ContextOverflow("too long".into())),
            reply(SUMMARY),
            reply("Answered."),
            reply(SUMMARY),
        ]));
        let sink = Arc::new(MemorySink::default());
        let cfg = config(model, &dir);
        let paths = cfg.paths.clone();
        let handle = with_sink(cfg, &sink);
        let (snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "go").await;
        // The summary is told like any request of the turn.
        let told = events
            .iter()
            .filter(|e| matches!(e, Event::Usage { .. }))
            .count();
        assert_eq!(told, 2);
        assert_eq!(finished_stats(&events).requests, 2);
        handle.send(Op::Command {
            command: Command::Compact,
        });
        let done = until(&mut rx, |e| matches!(e, Event::CompactionFinished { .. })).await;
        let Some(Event::CompactionFinished {
            ok: true,
            stats: Some(after),
        }) = done.last()
        else {
            panic!("no totals after /compact: {done:?}");
        };
        let records = sink.records();
        let seen: Vec<_> = records.iter().map(|r| (r.kind, r.turn)).collect();
        assert_eq!(
            seen,
            [
                (UsageKind::Compaction, Some(1)),
                (UsageKind::Turn, Some(1)),
                (UsageKind::Compaction, None),
            ]
        );
        assert_sums_to(&records, &snap.session.id, after);
        handle.send(Op::Shutdown);
        handle.closed().await;
        let loaded = low_core::session::load(&session_log(&paths, &dir, &snap)).unwrap();
        assert_sums_to(&records, &snap.session.id, &loaded.stats);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_retry_is_counted_on_the_request_that_answered() {
        let dir = tmp("retry");
        let busy = || ProviderError::Http {
            status: 503,
            body: "busy".into(),
            retry_after: Some(0),
        };
        let model = Arc::new(Scripted::new([
            Step::Fail(busy()),
            Step::Fail(busy()),
            reply("there you are"),
        ]));
        let sink = Arc::new(MemorySink::default());
        let handle = with_sink(config(model, &dir), &sink);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "hi").await;
        assert_eq!(finished_stats(&events).requests, 1);
        handle.send(Op::Shutdown);
        let records = sink.records();
        assert_eq!(records.len(), 1, "failed starts write nothing");
        assert_eq!(records[0].retries, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_interrupt_after_the_prompt_was_counted_records_a_partial_request() {
        let dir = tmp("cut");
        let prompt = Usage {
            input: 120,
            cache_read: 4000,
            cache_write: 300,
            cache_write_long: Some(100),
            ..Default::default()
        };
        let model = Arc::new(Scripted::new([Step::Cut(prompt.clone())]));
        let sink = Arc::new(MemorySink::default());
        let cfg = config(model, &dir);
        let handle = with_sink(cfg, &sink);
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("tell me"));
        let mut events = until(&mut rx, |e| matches!(e, Event::TextDelta { .. })).await;
        handle.send(Op::Interrupt);
        events.extend(until(&mut rx, |e| matches!(e, Event::TurnFinished { .. })).await);
        let stats = finished_stats(&events);
        let live = handle.attach().await.unwrap().0.stats;
        handle.send(Op::Shutdown);

        let records = sink.records();
        assert_eq!(records.len(), 1, "{records:?}");
        let r = &records[0];
        assert!(r.partial);
        assert_eq!((r.kind, r.turn), (UsageKind::Turn, Some(1)));
        assert_eq!(r.usage, prompt);
        assert!(r.cost_usd.unwrap() > 0.0, "what was read is billed");
        assert_eq!((stats.requests, &stats.usage), (1, &prompt));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Usage { usage, .. } if *usage == prompt))
        );
        assert_sums_to(&records, &snap.session.id, &live);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A local model that is ready at once and lets every pre-warm through.
    struct Ready;

    #[async_trait::async_trait]
    impl ModelSource for Ready {
        async fn ready(
            &self,
            _model: &ModelRef,
            _progress: &(dyn Fn(ServerEvent) + Send + Sync),
            _cancel: &CancellationToken,
        ) -> Result<Option<ModelFacts>, String> {
            Ok(None)
        }
        async fn switch(&self, _from: &ModelRef, _to: &ModelRef) -> Result<ModelSwap, String> {
            Err("no switching here".into())
        }
        fn hold_for_prewarm(&self, _model: &ModelRef) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn a_prewarm_is_recorded_and_not_counted() {
        let dir = tmp("prewarm");
        let model = Arc::new(Scripted::new([reply("hello")]).local());
        let sink = Arc::new(MemorySink::default());
        let cfg = EngineConfig {
            model_ref: ModelRef::new("local", "mock-model"),
            pricing: None,
            ..config(model.clone(), &dir)
        };
        let handle = spawn_with(
            cfg,
            Extras {
                models: Some(Arc::new(Ready)),
                usage: Some(sink.clone()),
                ..Default::default()
            },
        );
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::Prewarm);
        // Ops wait for the pre-warm: once this is answered, it is over.
        handle.send(Op::Command {
            command: Command::Stats,
        });
        let events = until(&mut rx, |e| matches!(e, Event::Report { .. })).await;
        assert_eq!(*model.prewarms.lock().unwrap(), 1);
        assert!(!events.iter().any(|e| matches!(e, Event::Usage { .. })));
        let stats = handle.attach().await.unwrap().0.stats;
        assert_eq!((stats.requests, stats.usage.prompt_total()), (0, 0));
        let records = sink.records();
        assert_eq!(records.len(), 1, "{records:?}");
        let r = &records[0];
        assert_eq!((r.kind, r.turn, r.seq), (UsageKind::Prewarm, None, 1));
        assert_eq!(r.billing, Billing::Local);
        assert_eq!((r.usage.input, r.cost_usd), (700, None));
        assert!(!r.partial);
        // It is no part of what the session shows.
        turn(&handle, &mut rx, "hi").await;
        let live = handle.attach().await.unwrap().0.stats;
        handle.send(Op::Shutdown);
        let records = sink.records();
        assert_eq!(records.len(), 2);
        assert_sums_to(&records, &snap.session.id, &live);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Switches to `to` at a dearer fixed price.
    struct Dearer(Arc<dyn Provider>);

    #[async_trait::async_trait]
    impl ModelSource for Dearer {
        async fn ready(
            &self,
            _model: &ModelRef,
            _progress: &(dyn Fn(ServerEvent) + Send + Sync),
            _cancel: &CancellationToken,
        ) -> Result<Option<ModelFacts>, String> {
            Ok(None)
        }
        async fn switch(&self, _from: &ModelRef, to: &ModelRef) -> Result<ModelSwap, String> {
            Ok(ModelSwap {
                provider: self.0.clone(),
                model: to.model.clone(),
                model_ref: to.clone(),
                kind: ProviderKind::Mock,
                window: 32_768,
                thinking: None,
                sampling: SamplingProfiles::default(),
                read_tps: None,
                strict_history: false,
                server: None,
                pricing: Some(low_core::pricing::fixed(10.0, 20.0)),
            })
        }
    }

    #[tokio::test]
    async fn a_model_switch_reprices_and_leaves_earlier_costs_as_they_were() {
        let dir = tmp("switch");
        let fixed = Usage {
            input: 1_000_000,
            output: 0,
            ..Default::default()
        };
        let first = Arc::new(Scripted::new([Step::Reply(
            MockReply::text("cheap"),
            Some(fixed.clone()),
        )]));
        let second: Arc<dyn Provider> = Arc::new(Scripted::new([Step::Reply(
            MockReply::text("dear"),
            Some(fixed.clone()),
        )]));
        let sink = Arc::new(MemorySink::default());
        let cfg = config(first, &dir);
        let paths = cfg.paths.clone();
        let handle = spawn_with(
            cfg,
            Extras {
                models: Some(Arc::new(Dearer(second))),
                usage: Some(sink.clone()),
                ..Default::default()
            },
        );
        let (snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "one").await;
        let other = ModelRef::new("mock", "other-model");
        handle.send(Op::SetModel {
            model: other.clone(),
        });
        until(&mut rx, |e| matches!(e, Event::ModelChanged { .. })).await;
        turn(&handle, &mut rx, "two").await;
        let live = handle.attach().await.unwrap().0.stats;
        handle.send(Op::Shutdown);
        handle.closed().await;

        let records = sink.records();
        assert_eq!(records.len(), 2);
        assert!((records[0].cost_usd.unwrap() - 1.0).abs() < 1e-9);
        assert!((records[1].cost_usd.unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(records[1].model, "other-model");
        assert_ne!(records[0].price, records[1].price);
        // The log still says what the first request cost when it ran.
        let log = logged(&session_log(&paths, &dir, &snap));
        assert_eq!(log, records);
        assert_sums_to(&records, &snap.session.id, &live);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stats_name_cache_writes_reasoning_and_the_cost() {
        let dir = tmp("stats");
        let model = Arc::new(Scripted::new([Step::Reply(
            MockReply::text("ok"),
            Some(Usage {
                web_searches: 0,
                cache_write_reported: None,
                input: 1000,
                cache_read: 4000,
                cache_write: 500,
                output: 200,
                reasoning: Some(120),
                cache_write_long: None,
            }),
        )]));
        let sink = Arc::new(MemorySink::default());
        let handle = with_sink(config(model, &dir), &sink);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "hi").await;
        handle.send(Op::Command {
            command: Command::Stats,
        });
        let events = until(&mut rx, |e| matches!(e, Event::Report { .. })).await;
        handle.send(Op::Shutdown);
        let Some(Event::Report { body, .. }) = events.last() else {
            panic!("no report");
        };
        assert!(
            body.contains("prompt tokens 5500 (4000 cached, 500 cache-written)"),
            "{body}"
        );
        assert!(body.contains("output tokens 200 (120 reasoning)"), "{body}");
        // 1000 + 4000 + 500 in at $1 a million, 200 out at $2: $0.0059.
        assert!(body.ends_with("\ncost $0.006"), "{body}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn cached(input: u64, cache_read: u64) -> Option<Usage> {
        Some(Usage {
            input,
            cache_read,
            output: 10,
            ..Default::default()
        })
    }

    fn notices(events: &[Event]) -> Vec<String> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Notice { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// Each request expects to read back what the one before it sent (same epoch and
    /// model); one that reads less than 80 % of that says why, `unknown` when nothing
    /// LOW did explains it, and the first miss of each reason is told once.
    #[tokio::test]
    async fn each_request_records_what_it_expected_from_the_cache_and_why_it_missed() {
        use low_types::CacheMiss;
        let dir = tmp("cache");
        std::fs::write(dir.join("notes.txt"), "the secret is 42\n").unwrap();
        let model = Arc::new(
            Scripted::new([
                Step::Reply(
                    MockReply::tool("c1", "read", json!({"path": "notes.txt"})),
                    cached(1000, 0),
                ),
                Step::Reply(MockReply::text("It is 42."), cached(100, 1000)),
                // Nothing changed, yet nothing was read back: the alarm.
                Step::Reply(MockReply::text("Still 42."), cached(1200, 0)),
                Step::Reply(MockReply::text("Again 42."), cached(100, 1200)),
                // After a top-level effort change.
                Step::Reply(MockReply::text("Low 42."), cached(1400, 0)),
                // After a rewind.
                Step::Reply(MockReply::text("Back."), cached(900, 0)),
            ])
            .cached(),
        );
        let sink = Arc::new(MemorySink::default());
        let mut cfg = config(model, &dir);
        cfg.reasoning = Some(low_types::ReasoningLevel::High);
        let handle = with_sink(cfg, &sink);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "what is the secret?").await;
        let second = turn(&handle, &mut rx, "and now?").await;
        assert_eq!(
            notices(&second),
            ["The provider did not reuse the cached prompt this time (re-read 1K tokens, $0.001)."]
        );
        let third = turn(&handle, &mut rx, "once more").await;
        assert!(notices(&third).is_empty(), "{:?}", notices(&third));
        handle.send(Op::SetReasoning {
            level: Some(low_types::ReasoningLevel::Low),
        });
        let fourth = turn(&handle, &mut rx, "quickly").await;
        let told = notices(&fourth);
        assert!(
            told[0].starts_with("Effort changed: this model reads the whole conversation again"),
            "{told:?}"
        );
        assert_eq!(
            told[1],
            "Cache missed (effort changed): re-read 1K tok, $0.001"
        );
        let user = fourth
            .iter()
            .find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == low_types::Origin::User => Some(i.id),
                _ => None,
            })
            .unwrap();
        handle.send(Op::Rewind {
            to: user,
            conversation: true,
            files: false,
        });
        turn(&handle, &mut rx, "instead").await;
        handle.send(Op::Shutdown);
        let got: Vec<(u64, Option<CacheMiss>)> = sink
            .records()
            .iter()
            .map(|r| (r.cache_expect, r.cache_miss))
            .collect();
        assert_eq!(
            got,
            [
                (0, None),
                (1000, None),
                (1100, Some(CacheMiss::Unknown)),
                (1200, None),
                (1300, Some(CacheMiss::Effort)),
                (1400, Some(CacheMiss::Rewind)),
            ]
        );
        assert!(
            sink.records()
                .iter()
                .all(|r| r.missed_cache() == r.cache_miss.is_some())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On the ChatGPT plan route a miss nothing LOW did explains is the server's routing:
    /// it is recorded, and told to nobody.
    #[tokio::test]
    async fn the_plan_route_records_an_unknown_miss_without_a_notice() {
        use low_types::CacheMiss;
        let dir = tmp("cache-plan");
        let mut model = Scripted::new([
            Step::Reply(MockReply::text("one"), cached(1000, 0)),
            Step::Reply(MockReply::text("two"), cached(1200, 0)),
            Step::Reply(MockReply::text("three"), cached(100, 2300)),
        ])
        .cached();
        model.kind = Some(ProviderKind::OpenAiResponses);
        let sink = Arc::new(MemorySink::default());
        let handle = with_sink(config(Arc::new(model), &dir), &sink);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "first").await;
        let second = turn(&handle, &mut rx, "second").await;
        assert!(notices(&second).is_empty(), "{:?}", notices(&second));
        turn(&handle, &mut rx, "third").await;
        handle.send(Op::Shutdown);
        let got: Vec<Option<CacheMiss>> = sink.records().iter().map(|r| r.cache_miss).collect();
        assert_eq!(got, [None, Some(CacheMiss::Unknown), None]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A local server's KV cache serves whoever else uses it: nothing is expected of it.
    #[tokio::test]
    async fn a_local_model_expects_nothing_of_its_cache() {
        let dir = tmp("cache-local");
        let model = Arc::new(Scripted::new([
            Step::Reply(MockReply::text("one"), cached(1000, 0)),
            Step::Reply(MockReply::text("two"), cached(1200, 0)),
        ]));
        let sink = Arc::new(MemorySink::default());
        let handle = with_sink(config(model, &dir), &sink);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "a").await;
        turn(&handle, &mut rx, "b").await;
        handle.send(Op::Shutdown);
        assert!(
            sink.records()
                .iter()
                .all(|r| r.cache_expect == 0 && r.cache_miss.is_none())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On a model that takes per-message effort, a change rides as a control message right
    /// before the next user message: the top-level effort stays as the epoch froze it, and
    /// every earlier message is sent as it was.
    #[tokio::test]
    async fn an_effort_change_rides_as_a_control_message_and_keeps_the_prefix() {
        use low_types::{Control, ReasoningLevel, Role};
        let dir = tmp("effort");
        let mut mock = MockProvider::new([
            MockReply::text("one"),
            MockReply::text("two"),
            MockReply::text("three"),
        ])
        .with_usage([500, 600, 700].map(|read| Usage {
            input: 100,
            cache_read: read - 100,
            output: 10,
            ..Default::default()
        }));
        mock.cache = low_providers::CacheKind::Explicit;
        let mock = Arc::new(mock);
        let sink = Arc::new(MemorySink::default());
        let mut cfg = config(mock.clone(), &dir);
        cfg.kind = ProviderKind::Anthropic;
        cfg.model = "claude-opus-5-5".into();
        cfg.reasoning = Some(ReasoningLevel::High);
        let handle = with_sink(cfg, &sink);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "a").await;
        handle.send(Op::SetReasoning {
            level: Some(ReasoningLevel::Low),
        });
        let second = turn(&handle, &mut rx, "b").await;
        assert!(notices(&second).is_empty(), "{:?}", notices(&second));
        let control = second.iter().find_map(|e| match e {
            Event::ItemCommitted(i) if i.origin == low_types::Origin::Control => Some(i.clone()),
            _ => None,
        });
        assert!(
            control.is_some(),
            "the control item is committed (and logged)"
        );
        // The same level again adds nothing.
        handle.send(Op::SetReasoning {
            level: Some(ReasoningLevel::Low),
        });
        turn(&handle, &mut rx, "c").await;
        handle.send(Op::Shutdown);
        let reqs = mock.requests.lock().unwrap();
        assert!(
            reqs.iter()
                .all(|r| r.reasoning.level == Some(ReasoningLevel::High)),
            "the top-level effort stays frozen"
        );
        let m1 = &reqs[1].messages;
        assert_eq!(m1.len(), 4);
        assert_eq!(
            m1[2].control,
            Some(Control::Effort {
                level: ReasoningLevel::Low
            })
        );
        assert_eq!(m1[3].role, Role::User);
        assert!(!m1[3].is_control());
        for w in reqs.windows(2) {
            assert_eq!(w[0].messages[..], w[1].messages[..w[0].messages.len()]);
        }
        let controls = reqs[2].messages.iter().filter(|m| m.is_control()).count();
        assert_eq!(controls, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
